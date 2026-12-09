//! Click the glass to change its angle over the printed line pattern.
mod glass;

use anyhow::Result;
use solor::{Styled, Ui, color_stop, component, div, layout::Origin, linear_gradient, px, rgb};
use solor_platform::{Renderer, WindowOptions, run_window};

fn main() -> Result<()> {
    let scene = component(|cx| {
        let angle = cx.signal(-0.30_f32);
        let glass = glass::shader();
        div()
            .w_full()
            .h_full()
            .paint(|cx| {
                let w = cx.size.width.get();
                let h = cx.size.height.get();
                cx.fill(
                    cx.size,
                    linear_gradient(
                        135.,
                        [
                            color_stop(rgb(0xffd3a0), 0.),
                            color_stop(rgb(0xe98974), 0.55),
                            color_stop(rgb(0x8d667a), 1.),
                        ],
                    )?,
                );
                cx.fill_circle(
                    Origin {
                        x: px(w * 0.69),
                        y: px(h * 0.34),
                    },
                    px(h * 0.23),
                    rgb(0xf5dfb3),
                )?;
                for i in 0..(h / 6.).ceil() as i32 + 16 {
                    let points = (0..=80).map(|j| {
                        let t = j as f32 / 80.;
                        Origin {
                            x: px(t * w),
                            y: px(
                                i as f32 * 6. - 48. + h * 0.11 * (t * 7. + i as f32 * 0.035).sin()
                            ),
                        }
                    });
                    cx.stroke_polyline(
                        points.collect::<std::rc::Rc<[_]>>(),
                        px(1.5),
                        rgb(0x493a55),
                    )?;
                }
                Ok(())
            })
            .child(
                div()
                    .absolute()
                    .inset(px(12.))
                    .paint(move |cx| {
                        let angle = *cx.read(angle)?;
                        glass::paint(cx, &glass, angle)
                    })
                    .on_click(move |cx| cx.update(angle, |v| *v = -*v)),
            )
    });
    run_window(
        WindowOptions::new("Backdrop glass · Click to rotate")
            .renderer(Renderer::Gpu)
            .size(px(640.), px(400.)),
        Ui::new(),
        scene,
    )
}
