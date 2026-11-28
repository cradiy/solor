use super::player::ACCENT;
use solor::{
    Context, Div, SharedString, Signal, Styled, div,
    layout::{Origin, Size},
    pointer::PointerEvent,
    px, rgb,
};
use solor_media::VideoPlayer;

fn fraction(event: &PointerEvent) -> f32 {
    let width = event.content_size().width.get();
    ((event.content_position().x.get() - 5.) / (width - 10.).max(1.)).clamp(0., 1.)
}

pub(super) fn rail(
    cx: &mut Context<'_>,
    player: VideoPlayer,
    progress: Signal<f32>,
    status: Signal<SharedString>,
) -> Div {
    let drag = cx.signal(None);
    div()
        .h(px(26.))
        .cursor_pointer()
        .paint(move |cx| {
            let length = (cx.size.width - px(10.)).max(px(0.));
            let offset = Origin {
                x: px(5.),
                y: cx.size.height / 2. - px(2.),
            };
            let size = Size {
                width: length,
                height: px(4.),
            };
            cx.fill_rounded_rect(offset, size, px(2.), rgb(0x47514c))?;
            let fraction = cx
                .read(drag)?
                .map(|(_, value)| value)
                .unwrap_or(*cx.read(progress)?);
            let played = length * fraction;
            cx.fill_rounded_rect(
                offset,
                Size {
                    width: played,
                    ..size
                },
                px(2.),
                ACCENT,
            )?;
            cx.fill_circle(
                Origin {
                    x: offset.x + played,
                    y: cx.size.height / 2.,
                },
                px(5.),
                ACCENT,
            )
        })
        .on_pointer_down({
            let player = player.clone();
            move |e, cx| {
                let playback = player.playback();
                if e.is_primary_action()
                    && playback.seekable == Some(true)
                    && playback.duration.is_some()
                    && cx.read(drag)?.is_none()
                {
                    cx.capture_pointer();
                    cx.set(drag, Some((e.pointer_id(), fraction(e))))?;
                }
                Ok(())
            }
        })
        .on_pointer_move(move |e, cx| {
            if cx.read(drag)?.is_some_and(|(id, _)| id == e.pointer_id()) {
                cx.set(drag, Some((e.pointer_id(), fraction(e))))?;
            }
            Ok(())
        })
        .on_pointer_up(move |e, cx| {
            if e.is_primary_action() && cx.read(drag)?.is_some_and(|(id, _)| id == e.pointer_id()) {
                cx.set(drag, None)?;
                if let Some(end) = player.playback().duration
                    && let Err(error) = player.seek(end.mul_f64(fraction(e) as f64))
                {
                    cx.set(status, error.to_string().into())?;
                }
            }
            Ok(())
        })
        .on_pointer_cancel(move |id, cx| {
            if cx.read(drag)?.is_some_and(|(owner, _)| owner == id) {
                cx.set(drag, None)?;
            }
            Ok(())
        })
}
