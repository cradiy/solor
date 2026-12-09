use anyhow::Result;
use solor::{
    FillRule, PaintContext,
    layout::{Origin, Size},
    px, rgb,
};
use solor_effects::PathMorph;
use std::f32::consts::TAU;

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

type Foot = [[f32; 2]; 3];
// Knee, ankle and toe in contact, compression, extension and suspension.
const HIND: [Foot; 4] = [
    [[101., 105.], [92., 119.], [101., 122.]],
    [[108., 103.], [84., 121.], [94., 122.]],
    [[86., 102.], [65., 113.], [56., 110.]],
    [[94., 98.], [104., 106.], [116., 105.]],
];
const FORE: [Foot; 4] = [
    [[147., 103.], [156., 119.], [165., 122.]],
    [[139., 111.], [135., 120.], [143., 122.]],
    [[130., 104.], [122., 108.], [127., 101.]],
    [[148., 95.], [162., 100.], [175., 98.]],
];

fn leg(
    cx: &mut PaintContext<'_>,
    phase: f32,
    hip: [f32; 2],
    poses: &[Foot; 4],
    color: u32,
) -> Result<()> {
    let cycle = phase.rem_euclid(1.) * 4.;
    let i = cycle.floor() as usize % 4;
    let t = cycle.fract();
    let joint = |k: usize, axis: usize| {
        let [a, b, c, d] = [3, 0, 1, 2].map(|offset| poses[(i + offset) % 4][k][axis]);
        b + 0.5 * t * ((c - a) + t * ((2. * a - 5. * b + 4. * c - d) + t * (3. * (b - c) + d - a)))
    };
    let [[kx, ky], [ax, ay], [tx, ty]] = [0, 1, 2].map(|k| [joint(k, 0), joint(k, 1)]);
    let [hx, hy] = hip;
    let knee = point(kx, ky);
    let ankle = point(ax, ay);
    cx.stroke_polyline([point(hx, hy), knee], px(10.), rgb(color))?;
    cx.stroke_polyline([knee, ankle], px(5.5), rgb(color))?;
    cx.stroke_polyline([ankle, point(tx, ty)], px(3.6), rgb(color))
}

pub(super) struct Fox {
    tail: PathMorph,
    blaze: PathMorph,
    body: PathMorph,
    head: PathMorph,
    cheek: PathMorph,
}

impl Fox {
    pub(super) fn new() -> Result<Self> {
        let morph = |a, b| PathMorph::from_svg(a, b, px(0.14));
        let head = "M131 79 Q138 68 144 63 L142 43 Q153 46 160 58 L169 48 L171 67 Q174 76 187 79 L193 80 Q184 91 168 92 Q150 97 135 94 Z";
        let cheek =
            "M146 77 Q156 77 163 84 Q173 81 187 80 L192 80 Q182 91 168 92 Q153 94 146 88 L151 87 Z";
        Ok(Self {
            tail: morph(
                "M99 82 C79 66 65 78 48 71 Q27 64 15 41 Q12 74 38 91 Q68 113 99 91 Z",
                "M99 82 C79 63 67 65 51 58 Q33 49 28 27 Q16 56 37 80 Q65 108 99 91 Z",
            )?,
            blaze: morph(
                "M15 41 Q26 63 48 71 L55 82 L45 78 L48 86 Q24 77 17 58 Z",
                "M28 27 Q32 48 51 58 L56 70 L47 65 L48 73 Q29 62 26 44 Z",
            )?,
            body: morph(
                "M77 83 Q85 68 108 71 Q126 75 143 68 L155 82 Q150 95 129 96 Q112 95 100 104 Q84 111 76 98 Q71 93 77 83 Z",
                "M75 81 Q86 68 107 73 Q132 79 145 68 L155 81 Q150 93 131 94 Q106 90 94 99 Q79 106 73 94 Q70 88 75 81 Z",
            )?,
            head: morph(head, head)?,
            cheek: morph(cheek, cheek)?,
        })
    }

    pub(super) fn paint(&self, cx: &mut PaintContext<'_>, phase: f32) -> Result<()> {
        let angle = TAU * phase;
        let lift = (1. - (angle - 1.).cos()) * 3.;
        let tail = (1. - (angle - 0.85).cos()) * 0.5;
        let rule = FillRule::NonZero;
        let width = 88. - lift * 3.;
        cx.fill_rounded_rect(
            point(115. - width * 0.5, 126.),
            Size {
                width: px(width),
                height: px(3.),
            },
            px(1.5),
            rgb(0xd4c8a8),
        )?;
        cx.with_offset(point(0., -lift), |cx| {
            leg(cx, phase + 0.12, [89., 88.], &HIND, 0x995437)?;
            leg(cx, phase + 0.14, [137., 85.], &FORE, 0x995437)?;
            self.tail.fill(cx, tail, rgb(0xd76531), rule)?;
            self.blaze.fill(cx, tail, rgb(0xfff8e6), rule)?;
            leg(cx, phase, [90., 89.], &HIND, 0xcb612e)?;
            leg(cx, phase, [140., 85.], &FORE, 0xbd572d)?;
            self.body.fill(cx, lift / 6., rgb(0xeb7936), rule)?;
            cx.with_offset(point(0., (angle + 0.25).sin() * 1.6), |cx| {
                self.head.fill(cx, 0., rgb(0xf28a43), rule)?;
                cx.fill_polygon(
                    [point(145., 47.), point(155., 58.), point(147., 61.)],
                    rgb(0x874433),
                )?;
                self.cheek.fill(cx, 0., rgb(0xfff8e6), rule)?;
                cx.fill_circle(point(170., 73.), px(2.), rgb(0x302d2a))?;
                cx.fill_polygon(
                    [point(185., 78.5), point(193.5, 79.5), point(189., 84.)],
                    rgb(0x302d2a),
                )
            })
        })
    }
}
