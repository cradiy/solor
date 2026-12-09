//! Playback-synchronized text with a soft reveal and cumulative phrase lift.
use anyhow::{Context as _, Result};
use solor::{
    Div, Signal, Styled, Ui, component, div, px, rgb, rgba,
    style::{TextAttributes, Typography, WhiteSpace},
    text,
};
use solor_effects::{TimedText, TimedTextStyle, TimedTextUnit};
use solor_platform::{WindowOptions, run_window};
use std::{rc::Rc, time::Duration};

type Piece = (&'static str, u64, u64);
const CHINESE: &[Piece] = &[
    ("长音符", 0, 1500),
    ("短", 1500, 1850),
    ("长旋律", 1850, 3450),
    ("快", 3450, 3750),
    ("长回声", 3750, 5750),
    ("啪", 5750, 6000),
];
const ENGLISH: &[Piece] = &[
    ("sustain", 0, 1500),
    ("short", 1500, 1850),
    ("melody", 1850, 3450),
    ("tap", 3450, 3750),
    ("long", 3750, 4550),
    ("echo", 4550, 5750),
    ("pop", 5750, 6000),
];
const MIXED: &[Piece] = &[
    ("长音符", 0, 1500),
    ("short", 1500, 1850),
    ("长旋律", 1850, 3450),
    ("tap", 3450, 3750),
    ("long", 3750, 4550),
    ("echo", 4550, 5750),
    ("快", 5750, 6000),
];

fn lyric(cx: &solor::Context<'_>, line: &str, pieces: &[Piece]) -> Result<TimedText> {
    let mut units = Vec::new();
    let mut cursor = 0;
    for (group, &(word, start, end)) in pieces.iter().enumerate() {
        let offset = cursor + line[cursor..].find(word).context("missing lyric")?;
        cursor = offset + word.len();
        if word.is_ascii() {
            units.push(
                TimedTextUnit::new(
                    offset..cursor,
                    Duration::from_millis(start)..Duration::from_millis(end),
                )
                .group(group),
            );
            continue;
        }
        let count = word.chars().count() as u64;
        for (i, (byte, ch)) in word.char_indices().enumerate() {
            let time = |n| Duration::from_millis(start + (end - start) * n / count);
            units.push(
                TimedTextUnit::new(
                    offset + byte..offset + byte + ch.len_utf8(),
                    time(i as u64)..time(i as u64 + 1),
                )
                .group(group),
            );
        }
    }
    TimedText::new(
        cx,
        line.to_owned(),
        units,
        &Typography {
            size: px(28.),
            line_height: px(44.),
            attributes: Some(Rc::new(TextAttributes {
                font_weight: Some(600),
                white_space: Some(WhiteSpace::Pre),
                ..Default::default()
            })),
            ..Default::default()
        },
        TimedTextStyle {
            active: rgb(0x67c7e9),
            inactive: rgba(0xe7edf840),
            ..Default::default()
        },
    )
}

fn row(label: &'static str, line: TimedText, position: Signal<Duration>) -> Div {
    div()
        .w_full()
        .flex_row()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .w(px(54.))
                .child(text(label).text_size(px(14.)).text_color(rgba(0xe7edf870))),
        )
        .child(line.element(position))
}

fn main() -> Result<()> {
    let mut ui = Ui::new();
    let lines = [
        (
            "中文",
            lyric(&ui.context(), "长音符短长旋律快长回声啪", CHINESE)?,
        ),
        (
            "EN",
            lyric(
                &ui.context(),
                "sustain  short  melody  tap  long echo  pop",
                ENGLISH,
            )?,
        ),
        (
            "混合",
            lyric(&ui.context(), "长音符short长旋律tap long echo快", MIXED)?,
        ),
    ];
    let view = component(move |cx| {
        let position = cx.signal(Duration::ZERO);
        let mut start = None;
        div()
            .w_full()
            .h_full()
            .items_center()
            .justify_center()
            .bg(rgb(0x090d18))
            .p(px(20.))
            .child(
                div()
                    .w_full()
                    .max_w(px(900.))
                    .items_stretch()
                    .px(px(42.))
                    .py(px(48.))
                    .gap(px(20.))
                    .rounded(px(28.))
                    .bg(rgb(0x11182a))
                    .child(
                        div()
                            .gap(px(4.))
                            .child(
                                text("PROGRESSIVE WORD LIFT")
                                    .text_color(rgb(0x8be9fd))
                                    .text_size(px(14.)),
                            )
                            .child(
                                text("RISES DURING PLAYBACK · HOLDS AT WORD END")
                                    .text_color(rgba(0xe7edf880))
                                    .text_size(px(14.)),
                            )
                            .child(
                                text("SEGMENTATION  ·  EXPLICIT UTF-8 RANGES")
                                    .text_color(rgba(0xe7edf860))
                                    .text_size(px(14.)),
                            ),
                    )
                    .children(lines.map(|(label, line)| row(label, line, position))),
            )
            .on_frame(move |now, cx| {
                let elapsed = now.saturating_sub(*start.get_or_insert(now));
                cx.set(
                    position,
                    Duration::from_nanos((elapsed.as_nanos() % 6_000_000_000) as u64),
                )
            })
    });
    run_window(
        WindowOptions::new("Timed text").size(px(1280.), px(620.)),
        ui,
        view,
    )
}
