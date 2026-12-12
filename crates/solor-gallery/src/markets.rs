//! A deterministic quote feed driven by the window's frame opportunities.
mod chart;
use chart::{InspectSample, Inspection, chart};

use std::time::Duration;

use anyhow::Result;
use solor::{
    Context, Div, Fill, IntoElement, ListScrollHandle, ScrollAlignment, SharedString, Signal,
    Styled, component, div,
    keyboard::{Key, KeyBinding},
    pointer::ScrollDelta,
    px, rgb, text, uniform_list,
};

use crate::{activation_button, label};

const WATCHLIST: &str = "MarketWatchlist";
const PRICE_CHART: &str = "MarketPriceChart";

enum ZoomChart {
    In,
    Out,
}

enum SelectQuote {
    Previous,
    Next,
    First,
    Last,
}

pub(super) fn bind_keys(ui: &mut solor::Ui) {
    ui.bind_keys(
        [
            (Key::ArrowUp, SelectQuote::Previous),
            (Key::ArrowDown, SelectQuote::Next),
            (Key::Home, SelectQuote::First),
            (Key::End, SelectQuote::Last),
        ]
        .map(|(key, action)| KeyBinding::new(key, action).in_context(WATCHLIST)),
    );
    ui.bind_keys([
        KeyBinding::new(Key::ArrowUp, ZoomChart::In).in_context(PRICE_CHART),
        KeyBinding::new(Key::ArrowDown, ZoomChart::Out).in_context(PRICE_CHART),
        KeyBinding::new(Key::ArrowLeft, InspectSample::Older).in_context(PRICE_CHART),
        KeyBinding::new(Key::ArrowRight, InspectSample::Newer).in_context(PRICE_CHART),
        KeyBinding::new(Key::Home, InspectSample::Oldest).in_context(PRICE_CHART),
        KeyBinding::new(Key::End, InspectSample::Latest).in_context(PRICE_CHART),
        KeyBinding::new(Key::Escape, InspectSample::Dismiss).in_context(PRICE_CHART),
    ]);
}

const SYMBOLS: [(&str, &str, i32); 6] = [
    ("ORBX", "Orbex Freight", 4895),
    ("KLPW", "Kelpwise Foods", 2138),
    ("VLTG", "Voltgrid Energy", 11307),
    ("LUMO", "Lumora Optics", 23483),
    ("BRXH", "Brixhill Homes", 6901),
    ("QBFG", "Qubit Forge", 1798),
];
const PERIODS: usize = 96;
const MIN_VISIBLE: usize = 12;
const TICKS: usize = 32;
const AVERAGE_PERIODS: usize = 16;
const AVERAGE_INK: solor::Rgba = rgb(0xf7b64d);
const BASE: solor::Rgba = rgb(0x12161e);
const PANEL: solor::Rgba = rgb(0x191f29);
const ACTIVE: solor::Rgba = rgb(0x293a42);
const INK: solor::Rgba = rgb(0xf1f4f6);
const DIM: solor::Rgba = rgb(0xa1adb9);
const UP: solor::Rgba = rgb(0x60ddba);
const DOWN: solor::Rgba = rgb(0xff8492);

#[derive(Clone, Copy)]
struct QuoteSample {
    price: i32,
    average: f32,
}

struct Tape {
    samples: [QuoteSample; PERIODS],
    next: usize,
    price: i32,
    anchor: i32,
    seed: u32,
    rolling_sum: i32,
}

impl Tape {
    fn new(anchor: i32, seed: u32) -> Self {
        let mut tape = Self {
            samples: [QuoteSample {
                price: anchor,
                average: anchor as f32,
            }; PERIODS],
            next: 0,
            price: anchor,
            anchor,
            seed,
            rolling_sum: anchor * AVERAGE_PERIODS as i32,
        };
        // Warm the moving average before any of its samples become visible.
        for _ in 0..(PERIODS + AVERAGE_PERIODS - 1) {
            tape.advance();
        }
        tape
    }

    fn range(&self) -> (i32, i32) {
        self.samples
            .iter()
            .fold((self.price, self.price), |(lo, hi), sample| {
                (
                    lo.min(sample.price).min(sample.average.floor() as i32),
                    hi.max(sample.price).max(sample.average.ceil() as i32),
                )
            })
    }

    fn change(&self) -> SharedString {
        format!(
            "{:+.2}%",
            100.0 * f64::from(self.price - self.anchor) / f64::from(self.anchor)
        )
        .into()
    }

    fn ink(&self) -> solor::Rgba {
        if self.price >= self.anchor { UP } else { DOWN }
    }

    fn advance(&mut self) {
        for _ in 0..TICKS {
            self.seed ^= self.seed << 13;
            self.seed ^= self.seed >> 17;
            self.seed ^= self.seed << 5;
            self.price += (self.seed % 9) as i32 - 4 + (self.anchor - self.price) / 160;
        }
        let leaving = (self.next + PERIODS - AVERAGE_PERIODS) % PERIODS;
        self.rolling_sum += self.price - self.samples[leaving].price;
        self.samples[self.next] = QuoteSample {
            price: self.price,
            average: self.rolling_sum as f32 / AVERAGE_PERIODS as f32,
        };
        self.next = (self.next + 1) % PERIODS;
    }
}

type Feed = [Signal<Tape>; SYMBOLS.len()];

#[derive(Clone, Copy)]
struct Quotes {
    inspection: Inspection,
    rows: [Signal<SharedString>; SYMBOLS.len()],
    highlight: [Signal<Fill>; SYMBOLS.len()],
    selected: Signal<usize>,
    symbol: Signal<SharedString>,
    name: Signal<SharedString>,
    last: Signal<SharedString>,
    reference: Signal<SharedString>,
    high: Signal<SharedString>,
    low: Signal<SharedString>,
    row_change: [Signal<SharedString>; SYMBOLS.len()],
    row_ink: [Signal<solor::Rgba>; SYMBOLS.len()],
    change: Signal<SharedString>,
    ink: Signal<solor::Rgba>,
}

fn price(cents: i32) -> SharedString {
    format!("{:.2}", f64::from(cents) / 100.0).into()
}

impl Quotes {
    fn select(&self, cx: &mut Context<'_>, i: usize, tape: Signal<Tape>) -> Result<()> {
        let previous = *cx.read(self.selected)?;
        if previous == i {
            return Ok(());
        }
        let (symbol, name, anchor) = SYMBOLS[i];
        cx.set(self.highlight[previous], PANEL.into())?;
        cx.set(self.highlight[i], ACTIVE.into())?;
        cx.set(self.selected, i)?;
        cx.set(self.symbol, symbol.into())?;
        cx.set(self.name, name.into())?;
        cx.set(self.reference, price(anchor))?;
        self.detail(cx, i, tape)
    }

    fn detail(&self, cx: &mut Context<'_>, i: usize, tape: Signal<Tape>) -> Result<()> {
        let (lo, hi) = cx.read(tape)?.range();
        cx.set(self.high, price(hi))?;
        cx.set(self.low, price(lo))?;
        cx.set(self.last, cx.read(self.rows[i])?.clone())?;
        cx.set(self.change, cx.read(self.row_change[i])?.clone())?;
        cx.set(self.ink, *cx.read(self.row_ink[i])?)?;
        self.inspection.refresh(cx, tape)
    }
}

fn watchlist(quotes: Quotes, feed: Feed) -> Div {
    let list = div().w(px(210.0)).items_stretch().bg(PANEL).child(
        div()
            .px(px(14.0))
            .h(px(42.0))
            .flex_row()
            .items_center()
            .justify_between()
            .child(label("Watchlist", 15.0, 22.0))
            .child(label("6 symbols", 11.0, 18.0).text_color(DIM)),
    );
    let rows = uniform_list(SYMBOLS.len(), px(51.0), move |i| {
        let (symbol, name, _) = SYMBOLS[i];
        let tape = feed[i];
        div()
            .px(px(14.0))
            .justify_center()
            .items_stretch()
            .bg(quotes.highlight[i])
            .child(
                div()
                    .flex_row()
                    .justify_between()
                    .child(label(symbol, 14.0, 20.0))
                    .child(
                        text(quotes.rows[i])
                            .text_size(px(14.0))
                            .line_height(px(20.0)),
                    ),
            )
            .child(
                div()
                    .flex_row()
                    .justify_between()
                    .child(label(name, 11.0, 17.0).text_color(DIM))
                    .child(
                        text(quotes.row_change[i])
                            .text_size(px(11.0))
                            .line_height(px(17.0))
                            .text_color(quotes.row_ink[i]),
                    ),
            )
            .cursor_pointer()
            .on_click(move |cx| quotes.select(cx, i, tape))
    });
    let scroll = ListScrollHandle::new();
    list.key_context(WATCHLIST)
        .focus_indicator(crate::viewport_focus_indicator)
        .child(rows.scroll_handle(&scroll).flex_1())
        .on_action(move |action: &SelectQuote, cx| {
            let current = *cx.read(quotes.selected)?;
            let last = SYMBOLS.len() - 1;
            let index = match action {
                SelectQuote::Previous => current.saturating_sub(1),
                SelectQuote::Next => (current + 1).min(last),
                SelectQuote::First => 0,
                SelectQuote::Last => last,
            };
            quotes.select(cx, index, feed[index])?;
            scroll.scroll_to(index, ScrollAlignment::Nearest);
            Ok(())
        })
}

fn live_updates(
    feed: Feed,
    quotes: Quotes,
    fps: Signal<SharedString>,
    timing: Signal<Option<(Duration, u32)>>,
) -> impl FnMut(Duration, &mut Context<'_>) -> Result<()> {
    move |now, cx| {
        for (i, tape) in feed.iter().copied().enumerate() {
            let (last, change, ink) = cx.update_in_place(tape, |tape| {
                tape.advance();
                (price(tape.price), tape.change(), tape.ink())
            })?;
            cx.set(quotes.rows[i], last)?;
            cx.set(quotes.row_change[i], change)?;
            cx.set(quotes.row_ink[i], ink)?;
        }
        let i = *cx.read(quotes.selected)?;
        quotes.detail(cx, i, feed[i])?;
        let rate = cx.update_in_place(timing, |sample| {
            let Some((start, intervals)) = sample else {
                *sample = Some((now, 0));
                return None;
            };
            *intervals += 1;
            let elapsed = now.saturating_sub(*start);
            if elapsed < Duration::from_secs(1) {
                return None;
            }
            let rate = f64::from(*intervals) / elapsed.as_secs_f64();
            *sample = Some((now, 0));
            Some(rate)
        })?;
        if let Some(rate) = rate {
            cx.set(fps, format!("{rate:.1}").into())?;
        }
        Ok(())
    }
}

#[solor::lazy_page]
pub(super) fn market(compact: bool) -> impl IntoElement {
    component(move |cx| {
        let tapes: [Tape; SYMBOLS.len()] =
            std::array::from_fn(|i| Tape::new(SYMBOLS[i].2, 9127 + i as u32 * 31));
        let (lo, hi) = tapes[0].range();
        let inspection = Inspection::new(cx);
        let quotes = Quotes {
            inspection,
            reference: cx.signal(price(SYMBOLS[0].2)),
            low: cx.signal(price(lo)),
            high: cx.signal(price(hi)),
            row_change: std::array::from_fn(|i| cx.signal(tapes[i].change())),
            row_ink: std::array::from_fn(|i| cx.signal(tapes[i].ink())),
            selected: cx.signal(0),
            rows: std::array::from_fn(|i| cx.signal(price(tapes[i].price))),
            highlight: std::array::from_fn(|i| {
                cx.signal(if i == 0 { ACTIVE.into() } else { PANEL.into() })
            }),
            symbol: cx.signal(SYMBOLS[0].0.into()),
            name: cx.signal(SYMBOLS[0].1.into()),
            last: cx.signal(price(tapes[0].price)),
            change: cx.signal(tapes[0].change()),
            ink: cx.signal(tapes[0].ink()),
        };
        let feed = tapes.map(|tape| cx.signal(tape));
        let running = cx.signal(true);
        let timing = cx.signal(None);
        let fps = cx.signal(SharedString::from("--"));
        let action = cx.signal(SharedString::from("Pause"));
        let toggle_feed = move |cx: &mut Context<'_>| {
            let run = !*cx.read(running)?;
            cx.set(running, run)?;
            cx.set(timing, None)?;
            cx.set(fps, "--".into())?;
            cx.set(action, if run { "Pause" } else { "Resume" }.into())
        };
        let toolbar = div()
            .flex_row()
            .items_center()
            .justify_between()
            .flex_wrap()
            .gap(px(if compact { 6.0 } else { 0.0 }))
            .min_h(px(55.0))
            .px(px(if compact { 14.0 } else { 18.0 }))
            .py(px(if compact { 8.0 } else { 0.0 }))
            .bg(PANEL)
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .gap(px(12.0))
                    .child(label("Markets", 22.0, 32.0))
                    .child(
                        div()
                            .flex_row()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().size(px(6.0)).rounded(px(3.0)).bg(DIM))
                            .child(label("Simulated feed", 12.0, 20.0).text_color(DIM)),
                    ),
            )
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(label("Callback FPS", 12.0, 20.0).text_color(DIM))
                    .child(text(fps).w(px(49.0)).text_color(UP))
                    .child(activation_button(
                        div()
                            .rounded(px(6.0))
                            .bg(ACTIVE)
                            .w(px(64.0))
                            .h(px(28.0))
                            .items_center()
                            .justify_center()
                            .child(text(action).text_size(px(13.0))),
                        Some(UP),
                        toggle_feed,
                    )),
            );
        let legend = |color, name| {
            div()
                .flex_row()
                .items_center()
                .gap(px(5.0))
                .child(div().size(px(6.0)).rounded(px(2.0)).bg(color))
                .child(label(name, 11.0, 18.0).text_color(DIM))
        };
        let visible = cx.signal(PERIODS);
        let sample_count = cx.signal(SharedString::from(format!("{PERIODS} samples")));
        let zoom = cx.signal(PERIODS as f32);
        let set_zoom = move |next: f32, cx: &mut Context<'_>| -> Result<()> {
            let next = next.clamp(MIN_VISIBLE as f32, PERIODS as f32);
            cx.set(zoom, next)?;
            let count = next.round() as usize;
            if count != *cx.read(visible)? {
                cx.set(visible, count)?;
                let tape = feed[*cx.read(quotes.selected)?];
                inspection.locate(cx, count, tape)?;
                cx.set(sample_count, format!("{count} samples").into())?;
            }
            Ok(())
        };
        let detail = div()
            .flex_1()
            .items_stretch()
            .p(px(if compact { 14.0 } else { 18.0 }))
            .gap(px(8.0))
            .overflow_hidden()
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex_row()
                            .items_baseline()
                            .gap(px(10.0))
                            .child(
                                text(quotes.symbol)
                                    .text_size(px(23.0))
                                    .line_height(px(32.0)),
                            )
                            .child(text(quotes.name).text_size(px(13.0)).text_color(DIM)),
                    )
                    .child(label("USD", 11.0, 18.0).text_color(DIM)),
            )
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_row()
                            .items_baseline()
                            .gap(px(10.0))
                            .child(
                                text(quotes.last)
                                    .text_size(px(if compact { 32.0 } else { 40.0 }))
                                    .letter_spacing(px(-1.0))
                                    .line_height(px(if compact { 40.0 } else { 50.0 })),
                            )
                            .child(text(quotes.change).text_color(quotes.ink)),
                    )
                    .child(
                        div()
                            .items_end()
                            .child(label("Reference price", 11.0, 17.0).text_color(DIM))
                            .child(text(quotes.reference).text_size(px(15.0))),
                    ),
            )
            .child(div().h(px(1.0)).bg(rgb(0x303843)))
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(label("Price history", 14.0, 22.0))
                    .child(
                        div()
                            .flex_row()
                            .gap(px(10.0))
                            .child(legend(UP, "Price"))
                            .child(legend(AVERAGE_INK, "MA 16")),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .flex_row()
                    .items_stretch()
                    .gap(px(6.0))
                    .on_scroll(move |event, cx| {
                        let current = *cx.read(zoom)?;
                        let pixels_per_sample = 2.0;
                        let used_y = event.delta.y.get().clamp(
                            (MIN_VISIBLE as f32 - current) * pixels_per_sample,
                            (PERIODS as f32 - current) * pixels_per_sample,
                        );
                        cx.propagate_remaining(ScrollDelta {
                            x: event.delta.x,
                            y: event.delta.y - px(used_y),
                        })?;
                        set_zoom(current + used_y / pixels_per_sample, cx)
                    })
                    .child(
                        chart(feed, quotes.selected, visible, inspection)
                            .key_context(PRICE_CHART)
                            .focus_indicator(crate::viewport_focus_indicator)
                            .on_action(move |action: &ZoomChart, cx| {
                                let current = *cx.read(zoom)?;
                                let next = match action {
                                    ZoomChart::In => current / 2.0,
                                    ZoomChart::Out => current * 2.0,
                                };
                                set_zoom(next, cx)
                            })
                            .flex_1()
                            .on_frame_when(running, live_updates(feed, quotes, fps, timing)),
                    )
                    .child(
                        div()
                            .w(px(43.0))
                            .justify_between()
                            .items_end()
                            .child(text(quotes.high).text_size(px(10.0)).text_color(DIM))
                            .child(text(quotes.low).text_size(px(10.0)).text_color(DIM)),
                    ),
            )
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .justify_between()
                    .gap(px(6.0))
                    .text_color(DIM)
                    .child(
                        div()
                            .flex_row()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(text(sample_count).text_size(px(11.0)).line_height(px(18.0)))
                            .child(label("Scroll or Up/Down to zoom", 11.0, 18.0)),
                    )
                    .child(
                        text(inspection.readout)
                            .text_size(px(11.0))
                            .line_height(px(18.0)),
                    ),
            );
        let body = if compact {
            let options = SYMBOLS
                .iter()
                .map(|&(symbol, name, _)| solor_widgets::SelectOption::new(symbol, name))
                .collect();
            div()
                .flex_1()
                .items_stretch()
                .child(
                    div().px(px(14.0)).pt(px(10.0)).child(
                        solor_widgets::Select::new(quotes.symbol, options)
                            .full_width()
                            .aria_label("Watchlist")
                            .style_with(|s, st| {
                                s.bg = PANEL.into();
                                s.value_fg = INK;
                                s.placeholder_fg = DIM;
                                s.icon_fg = DIM;
                                s.chevron_fg = DIM;
                                s.border_color = if st.hovered || st.open || st.focused {
                                    rgb(0x4b5563)
                                } else {
                                    rgb(0x303843)
                                };
                            })
                            .popup_style_with(|s| {
                                s.bg = PANEL.into();
                                s.border_color = rgb(0x303843);
                            })
                            .option_style_with(|s, st| {
                                s.bg = if st.selected || st.highlighted || st.hovered {
                                    ACTIVE.into()
                                } else {
                                    solor::Rgba::new(0, 0, 0, 0).into()
                                };
                                s.fg = INK;
                                s.description_fg = DIM;
                                s.check_fg = INK;
                            })
                            .on_change(move |symbol, cx| {
                                if let Some(i) =
                                    SYMBOLS.iter().position(|entry| entry.0 == symbol.as_ref())
                                {
                                    quotes.select(cx, i, feed[i])?;
                                }
                                Ok(())
                            }),
                    ),
                )
                .child(detail)
        } else {
            div()
                .flex_1()
                .flex_row()
                .items_stretch()
                .child(watchlist(quotes, feed))
                .child(detail)
        };
        div()
            .flex_1()
            .items_stretch()
            .bg(BASE)
            .text_color(INK)
            .child(toolbar)
            .child(body)
    })
}
