//! Click to compare the light trails with and without bloom.

use anyhow::Result;
use solor::{Bloom, Styled, Ui, bloom, component, div, layout::Origin, px, rgb};
use solor_platform::{WindowOptions, run_window};

fn main() -> Result<()> {
    let scene = component(|cx| {
        let settings = cx.signal(Bloom {
            intensity: 2.4,
            ..Default::default()
        });
        let trails = div().w_full().h_full().paint(move |cx| {
            let w = cx.size.width.get();
            let h = cx.size.height.get();
            for (phase, color) in [(0., 0xff936a), (2.10, 0x66ecd9), (4.19, 0xa899ff)] {
                for strand in 0..4 {
                    let k = strand as f32;
                    let points = (0..=160)
                        .map(|i| {
                            let t = i as f32 / 160.;
                            let envelope = (t * std::f32::consts::PI).sin();
                            let wave = (t * 7. + phase + k * 0.09).sin();
                            Origin {
                                x: px(w * (0.06 + 0.88 * t)),
                                y: px(h * (0.64 - 0.24 * t + envelope * wave * (0.19 + k * 0.016))),
                            }
                        })
                        .collect::<Vec<_>>();
                    cx.stroke_polyline(
                        points,
                        px(if strand == 0 { 3.5 } else { 1.5 }),
                        rgb(color),
                    )?;
                }
            }

            Ok(())
        });
        div()
            .w_full()
            .h_full()
            .bg(rgb(0x0c1020))
            .child(bloom(trails, settings))
            .on_click(move |cx| {
                cx.update(settings, |v| {
                    v.intensity = if v.intensity > 0. { 0. } else { 2.4 }
                })
            })
    });
    run_window(
        WindowOptions::new("Bloom · Click to compare").size(px(720.), px(380.)),
        Ui::new(),
        scene,
    )
}
