use crate::{INK, LINE, MUTED, Selection, label, theme_color, tone_sheet};
use solor::{
    Context, Div, IntoElement, ListScrollHandle, ListScrollPosition, Pixels, Signal, Styled,
    component, div,
    keyboard::{Key, KeyBinding},
    layout::{Origin, Size},
    pointer::PointerEvent,
    px, rgb, text, uniform_list,
};
use solor_widgets::scrollbar;

const COLORS: usize = 1 << 24;

const RGB_LIST: &str = "RgbList";

const ROW_HEIGHT: Pixels = px(40.0);

enum ScrollList {
    Start,
    End,
    Rows(i32),
    Pages(i32),
}

impl ScrollList {
    fn apply(&self, list: &ListScrollHandle, cx: &mut Context<'_>) -> anyhow::Result<()> {
        let Some(position) = list.position() else {
            return Ok(());
        };
        let delta = match *self {
            Self::Start => -position.max_offset_px,
            Self::End => position.max_offset_px,
            Self::Rows(rows) => f64::from(rows) * f64::from(ROW_HEIGHT),
            Self::Pages(pages) => f64::from(pages) * f64::from(position.viewport_height),
        };
        list.scroll_by_px(delta, cx)?;
        Ok(())
    }
}

pub(super) fn bind_keys(ui: &mut solor::Ui) {
    ui.bind_keys(
        [
            (Key::Home, ScrollList::Start),
            (Key::End, ScrollList::End),
            (Key::ArrowUp, ScrollList::Rows(-1)),
            (Key::ArrowDown, ScrollList::Rows(1)),
            (Key::PageUp, ScrollList::Pages(-1)),
            (Key::PageDown, ScrollList::Pages(1)),
        ]
        .map(|(key, action)| KeyBinding::new(key, action).in_context(RGB_LIST)),
    );
}

pub(super) fn palette(compact: bool) -> impl IntoElement {
    component(move |cx| {
        let modes = Selection::new(cx, 0, false);
        div()
            .flex_1()
            .items_stretch()
            .p(px(if compact { 14.0 } else { 22.0 }))
            .gap(px(8.0))
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        label(
                            "Color atlas",
                            if compact { 26.0 } else { 33.0 },
                            if compact { 34.0 } else { 44.0 },
                        )
                        .letter_spacing(px(-1.3)),
                    )
                    .child(modes.buttons(["RGB list", "Tone sheet"])),
            )
            .child_when(modes.choices[0].selected, rgb_list)
            .child_when(modes.choices[1].selected, move || {
                tone_sheet::sheet(compact)
            })
    })
}

fn rgb_list() -> impl IntoElement {
    component(|cx| {
        let (list, position) = ListScrollHandle::with_position_signal(cx);
        let seek = list.clone();
        let muted = theme_color(cx, "foreground_secondary", MUTED);
        div()
            .key_context(RGB_LIST)
            .focus_indicator(crate::viewport_focus_indicator)
            .on_action(move |action: &ScrollList, cx| action.apply(&seek, cx))
            .flex_1()
            .items_stretch()
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .child(label("16,777,216 colors", 13.0, 20.0).text_color(muted))
                    .child(
                        seek_bar(cx, list.clone(), position)
                            .flex_1()
                            .min_w(px(120.0)),
                    ),
            )
            .child(
                div()
                    .flex_row()
                    .items_stretch()
                    .flex_1()
                    .child(
                        uniform_list(COLORS, ROW_HEIGHT, move |index| color_row(index, muted))
                            .scroll_handle(&list)
                            .flex_1(),
                    )
                    .child(scrollbar(&list).ml(px(-12.0))),
            )
    })
}

fn color_row(index: usize, muted: Signal<solor::Rgba>) -> Div {
    // Interleave the channel bits so neighboring swatches span the RGB cube.
    let channel = |channel: usize| -> u8 {
        (0..8).fold(0, |value, bit| {
            (value << 1) | ((index >> (bit * 3 + channel)) & 1) as u8
        })
    };
    let (r, g, b) = (channel(0), channel(1), channel(2));
    let color = u32::from_be_bytes([0, r, g, b]);
    div()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .pr(px(16.0))
        .child(
            div()
                .w(px(56.0))
                .h(px(26.0))
                .rounded(px(6.0))
                .bg(rgb(color)),
        )
        .child(text(format!("#{color:06X}")).text_size(px(15.0)))
        .child(div().flex_1())
        .child(
            text(format!("rgb({r}, {g}, {b})"))
                .text_size(px(12.0))
                .text_color(muted),
        )
}

fn seek_bar(
    cx: &mut Context<'_>,
    list: ListScrollHandle,
    position: Signal<Option<ListScrollPosition>>,
) -> Div {
    let owner = cx.signal(None);
    let rail_color = theme_color(cx, "edge", LINE);
    let fill_color = theme_color(cx, "foreground", INK);
    let seek = move |event: &PointerEvent| -> anyhow::Result<()> {
        let width = f64::from(event.content_size().width);
        if width > 0.0 {
            list.scroll_to_percent(100.0 * f64::from(event.content_position().x) / width)?;
        }
        Ok(())
    };
    let press = seek.clone();
    let drag = seek.clone();
    div()
        .h(px(28.0))
        .px(px(8.0))
        .cursor_pointer()
        .paint(move |cx| {
            let Some(position) = *cx.read(position)? else {
                return Ok(());
            };
            let rail_tint = *cx.read(rail_color)?;
            let active_tint = *cx.read(fill_color)?;
            let x = cx.size.width * (position.percent() / 100.0) as f32;
            let y = cx.size.height / 2.0;
            let origin = Origin {
                x: px(0.0),
                y: y - px(2.0),
            };
            let rail = Size {
                width: cx.size.width,
                height: px(4.0),
            };
            cx.fill_rect(origin, rail, rail_tint)?;
            cx.fill_rect(origin, Size { width: x, ..rail }, active_tint)?;
            cx.fill_circle(Origin { x, y }, px(6.0), active_tint)
        })
        .on_pointer_down(move |event, cx| {
            if event.is_primary_action() && cx.read(owner)?.is_none() {
                press(event)?;
                cx.capture_pointer();
                cx.set(owner, Some(event.pointer_id()))?;
            }
            Ok(())
        })
        .on_pointer_move(move |event, cx| {
            if *cx.read(owner)? == Some(event.pointer_id()) {
                drag(event)?;
            }
            Ok(())
        })
        .on_pointer_up(move |event, cx| {
            if event.is_primary_action() && *cx.read(owner)? == Some(event.pointer_id()) {
                seek(event)?;
                cx.set(owner, None)?;
            }
            Ok(())
        })
        .on_pointer_cancel(move |id, cx| {
            if *cx.read(owner)? == Some(id) {
                cx.set(owner, None)?;
            }
            Ok(())
        })
}
