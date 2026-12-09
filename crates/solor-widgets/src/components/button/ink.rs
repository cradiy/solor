use std::time::Duration;

use solor::{
    Context, Div, Signal, Styled, div,
    layout::Origin,
    px,
    style::{PointerEvents, Property},
};

use super::ButtonVisual;

#[derive(Clone, Copy, PartialEq)]
struct Wave {
    center: Option<Origin>,
    started: Option<Duration>,
    released: Option<Duration>,
    radius: f32,
    opacity: f32,
}

#[derive(Clone, Copy)]
pub(super) struct Trigger {
    wave: Signal<Option<Wave>>,
    visual: Signal<ButtonVisual>,
}

impl Trigger {
    pub(super) fn begin(self, center: Option<Origin>, cx: &mut Context<'_>) -> anyhow::Result<()> {
        if cx.read(self.visual)?.ink_enabled {
            cx.set(
                self.wave,
                Some(Wave {
                    center,
                    started: None,
                    released: None,
                    radius: 0.,
                    opacity: 1.,
                }),
            )?;
        }
        Ok(())
    }
}

pub(super) struct Ripple {
    pub(super) trigger: Trigger,
    visible: Signal<bool>,
    running: Signal<bool>,
    pressed: Signal<bool>,
    duration: Duration,
}

impl Ripple {
    pub(super) fn attach_pointer(&self, node: Div) -> Div {
        let trigger = self.trigger;
        node.on_pointer_down(move |event, cx| {
            if event.is_primary_action() {
                trigger.begin(Some(event.local_position()), cx)?;
            }
            Ok(())
        })
    }

    pub(super) fn mount(
        cx: &mut Context<'_>,
        visual: Signal<ButtonVisual>,
        pressed: Signal<bool>,
        duration: Duration,
    ) -> Self {
        let wave = cx.signal(None::<Wave>);
        let running = cx
            .derived(move |r| {
                let held = *r.read(pressed)?;
                let Some(w) = *r.read(wave)? else {
                    return Ok(false);
                };
                Ok(w.radius < 1. || !held || !r.read(visual)?.ink_enabled)
            })
            .expect("button ink frames");
        let visible = cx
            .derived(move |r| Ok(r.read(wave)?.is_some()))
            .expect("active button ink");
        Self {
            trigger: Trigger { wave, visual },
            visible,
            running,
            pressed,
            duration,
        }
    }

    pub(super) fn attach_layer(self, node: Div) -> Div {
        node.relative()
            .child_when(self.visible, move || self.layer())
    }

    fn layer(&self) -> Div {
        let Trigger { wave, visual } = self.trigger;
        let Self {
            running,
            pressed,
            duration,
            ..
        } = *self;
        let ink = div().absolute().inset(px(0.)).paint(move |paint| {
            let Some(w) = *paint.read(wave)? else {
                return Ok(());
            };
            let v = paint.read(visual)?;
            if !v.ink_enabled {
                return Ok(());
            }
            let mut color = v.fg;
            color.alpha = (color.alpha as f32 * 0.10 * w.opacity).round() as u8;
            let size = paint.size;
            let center = w.center.unwrap_or(Origin {
                x: size.width * 0.5,
                y: size.height * 0.5,
            });
            let x = center.x.get().clamp(0., size.width.get());
            let y = center.y.get().clamp(0., size.height.get());
            let radius = x
                .max(size.width.get() - x)
                .hypot(y.max(size.height.get() - y));
            paint.fill_circle(Origin { x: px(x), y: px(y) }, px(radius * w.radius), color)
        });
        div()
            .absolute()
            .inset(px(0.))
            .rounded(Property::from_signal(visual, |v| v.radius))
            .overflow_hidden()
            .pointer_events(PointerEvents::None)
            .child(ink)
            .on_frame_when(running, move |now, cx| {
                let Some(mut w) = *cx.read(wave)? else {
                    return Ok(());
                };
                if !cx.read(visual)?.ink_enabled {
                    return cx.set(wave, None);
                }
                let age = now.saturating_sub(*w.started.get_or_insert(now));
                let t = (age.as_secs_f32() / duration.as_secs_f32()).min(1.);
                w.radius = 1. - (1. - t).powi(3);
                if !*cx.read(pressed)? {
                    let released = *w.released.get_or_insert(now);
                    w.opacity = 1. - (now.saturating_sub(released).as_secs_f32() / 0.15).min(1.);
                }
                cx.set(wave, (w.opacity > 0.).then_some(w))
            })
    }
}
