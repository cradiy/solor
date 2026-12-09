//! An unequal-vertex morph retains the corners of both authored contours.
use anyhow::Result;
use solor::{Draw, FillRule, Styled, Ui, component, div, layout::Size, px, rgb};
use solor_effects::PathMorph;

#[test]
fn unequal_contours_preserve_endpoints_and_interpolate_vertices() -> Result<()> {
    let shape = PathMorph::from_svg("M0 0H12V12H0Z", "M0 0L16 2L0 14Z", px(0.1))?;
    let mut ui = Ui::new();
    let progress = ui.context().signal(0f32);
    let view = ui.mount(component(move |_| {
        div().w_full().h_full().paint(move |cx| {
            let t = *cx.read(progress)?;
            shape.fill(cx, t, rgb(0xffffff), FillRule::NonZero)
        })
    }))?;
    ui.layout(
        view,
        Size {
            width: px(20.),
            height: px(20.),
        },
    )?;
    let mut render = |t| -> Result<Vec<[f32; 2]>> {
        ui.context().set(progress, t)?;
        ui.flush()?;
        let frame = ui.record_frame(view)?;
        let ring = frame
            .draws()
            .iter()
            .find_map(|draw| match draw {
                Draw::Polygon { contours, .. } => contours.first(),
                _ => None,
            })
            .expect("morph polygon");
        Ok(ring.iter().map(|p| [p.x.get(), p.y.get()]).collect())
    };
    let from = render(0.)?;
    let to = render(1.)?;
    let halfway = render(0.5)?;
    for corner in [[0., 0.], [12., 0.], [12., 12.], [0., 12.]] {
        assert!(from.contains(&corner));
    }
    for corner in [[0., 0.], [16., 2.], [0., 14.]] {
        assert!(to.contains(&corner));
    }
    for ((a, b), mid) in from.iter().zip(to).zip(halfway) {
        for i in 0..2 {
            assert!((mid[i] - (a[i] + b[i]) * 0.5).abs() < 1e-5);
        }
    }
    Ok(())
}
