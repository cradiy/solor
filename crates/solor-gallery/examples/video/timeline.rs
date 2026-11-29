use super::player::ACCENT;
use solor::{
    Div, SharedString, Signal, Styled, div,
    layout::{Origin, Size},
    pointer::{PointerEvent, PointerId},
    px, rgb,
};
use solor_media::{SeekMode, VideoPlayer, VideoSourceId};
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Drag {
    source: VideoSourceId,
    pointer: PointerId,
    duration: Duration,
    fraction: f32,
}

impl Drag {
    fn seek(self, player: &VideoPlayer, mode: SeekMode) -> anyhow::Result<()> {
        player.seek_if_current(
            self.source,
            self.duration.mul_f64(f64::from(self.fraction)),
            mode,
        )
    }
}

fn fraction(event: &PointerEvent) -> f32 {
    let width = event.content_size().width.get();
    ((event.content_position().x.get() - 5.) / (width - 10.).max(1.)).clamp(0., 1.)
}

pub(super) fn rail(
    drag: Signal<Option<Drag>>,
    seek_range: Signal<Option<(VideoSourceId, Duration)>>,
    player: VideoPlayer,
    progress: Signal<f32>,
    status: Signal<SharedString>,
) -> Div {
    let preview = player.clone();
    let begin = player.clone();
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
                .map(|d| d.fraction)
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
        .on_pointer_down(move |e, cx| {
            if e.is_primary_action()
                && let Some((source, duration)) = *cx.read(seek_range)?
                && cx.read(drag)?.is_none()
            {
                cx.capture_pointer();
                let next = Drag {
                    source,
                    pointer: e.pointer_id(),
                    duration,
                    fraction: fraction(e),
                };
                cx.set(drag, Some(next))?;
                if let Err(error) = next.seek(&begin, SeekMode::Preview) {
                    cx.set(status, error.to_string().into())?;
                }
            }
            Ok(())
        })
        .on_pointer_move(move |e, cx| {
            if let Some(d) = *cx.read(drag)?
                && d.pointer == e.pointer_id()
            {
                let next = Drag {
                    fraction: fraction(e),
                    ..d
                };
                if next != d {
                    cx.set(drag, Some(next))?;
                    if let Err(error) = next.seek(&preview, SeekMode::Preview) {
                        cx.set(status, error.to_string().into())?;
                    }
                }
            }
            Ok(())
        })
        .on_pointer_up(move |e, cx| {
            if e.is_primary_action()
                && let Some(d) = *cx.read(drag)?
                && d.pointer == e.pointer_id()
            {
                cx.set(drag, None)?;
                let end = Drag {
                    fraction: fraction(e),
                    ..d
                };
                if let Err(error) = end.seek(&player, SeekMode::Accurate) {
                    cx.set(status, error.to_string().into())?;
                }
            }
            Ok(())
        })
        .on_pointer_cancel(move |id, cx| {
            if cx.read(drag)?.is_some_and(|d| d.pointer == id) {
                cx.set(drag, None)?;
            }
            Ok(())
        })
}
