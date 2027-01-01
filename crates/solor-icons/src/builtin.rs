use std::{array, rc::Rc};

use anyhow::Result;
use solor::{Ink, PaintContext, layout::Origin, px};

/// Vector icons with a matching symbol for character grids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BuiltinIcon {
    /// Magnifying glass glyph for search fields.
    Search,
    /// Cross (`×`) glyph for clearing field contents.
    Clear,
    /// Open eye glyph indicating plaintext visibility / click to show.
    Eye,
    /// Slashed eye glyph indicating masked text / click to hide.
    EyeOff,
    /// Bottom-right diagonal drag grip for resizable multiline fields.
    ResizeGrip,
    /// Checkmark glyph for checked selection controls.
    Check,
    /// Horizontal bar glyph for indeterminate / mixed selection controls.
    Minus,
    /// Downward chevron glyph for closed dropdown triggers.
    ChevronDown,
    /// Upward chevron glyph for open dropdown triggers.
    ChevronUp,
    /// Leftward chevron glyph for previous-page and back triggers.
    ChevronLeft,
    /// Rightward chevron glyph for submenu triggers.
    ChevronRight,
    /// Window with a left sidebar and two menu lines.
    SidebarLeft,
    /// Horizontal minimize glyph for window title bars.
    WindowMinimize,
    /// Single square maximize glyph for window title bars.
    WindowMaximize,
    /// Overlapping double-square restore glyph for maximized window title bars.
    WindowRestore,
    /// Cross (`×`) close glyph for window title bars.
    WindowClose,
    /// Plus (`+`) glyph for adding items or tabs.
    Plus,
    /// Circle-enclosed `i` glyph for informational feedback.
    Info,
    /// Circle-enclosed checkmark glyph for success feedback.
    CircleCheck,
    /// Circle-enclosed `!` glyph for warning feedback.
    CircleAlert,
    /// Circle-enclosed `×` glyph for error feedback.
    CircleX,
    /// Open spinner arc glyph for indeterminate loading feedback.
    Loader,
    /// Calendar glyph for date pickers.
    Calendar,
}

impl BuiltinIcon {
    /// Returns the symbol used on character grids.
    pub fn cell_glyph(self) -> &'static str {
        match self {
            Self::Search => "⌕",
            Self::Clear | Self::WindowClose | Self::CircleX => "×",
            Self::Eye => "◉",
            Self::EyeOff => "⊘",
            Self::ResizeGrip => "◢",
            Self::Check | Self::CircleCheck => "✓",
            Self::Minus | Self::WindowMinimize => "−",
            Self::ChevronDown => "▾",
            Self::ChevronUp => "▴",
            Self::ChevronLeft => "‹",
            Self::ChevronRight => "›",
            Self::SidebarLeft => "◧",
            Self::WindowMaximize => "□",
            Self::WindowRestore => "❐",
            Self::Plus => "+",
            Self::Info => "i",
            Self::CircleAlert => "!",
            Self::Loader => "◌",
            Self::Calendar => "▦",
        }
    }

    /// Draws the icon centered in the current paint bounds.
    pub fn paint(self, cx: &mut PaintContext<'_>, color: impl Into<Ink>) -> Result<()> {
        let w = cx.size.width.get();
        let h = cx.size.height.get();
        let side = w.min(h);
        if side <= 0.0 {
            return Ok(());
        }

        let color = color.into();
        let unit = side / 24.;
        let pt = |x: f32, y: f32| Origin {
            x: px((w - side) * 0.5 + x * unit),
            y: px((h - side) * 0.5 + y * unit),
        };
        // Keep thin strokes visible without closing the gaps in the smallest icons.
        let stroke = px((1.9 * unit).max(1.4).min(2.5 * unit));
        let window_stroke = px(2. * unit);
        let polar = |x: f32, y: f32, radius: f32, degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            pt(x + radius * cos, y + radius * sin)
        };
        // Chord error scales with radius divided by the square of the segment count.
        let quarter_steps =
            |radius: f32| (2. * (radius * unit).sqrt()).round().clamp(2., 16.) as usize;
        let ring = |cx: &mut PaintContext<'_>| {
            let n = quarter_steps(9.5);
            let step = 90. / n as f32;
            cx.stroke_polygon(
                points(4 * n, |i| polar(12., 12., 9.5, i as f32 * step)),
                stroke,
                color.clone(),
            )
        };
        let rounded_rect = |[left, top, right, bottom]: [f32; 4], r, corner_count| {
            let corners = [
                (left + r, top + r),
                (right - r, top + r),
                (right - r, bottom - r),
                (left + r, bottom - r),
            ];
            let n = quarter_steps(r);
            let step = 90. / n as f32;
            points((n + 1) * corner_count, |i| {
                let corner = i / (n + 1);
                let (x, y) = corners[corner];
                let start = (corner as f32 - 2.) * 90.;
                polar(x, y, r, start + (i % (n + 1)) as f32 * step)
            })
        };
        // Both arms share one coverage mask so a translucent cross has uniform opacity.
        let cross = |dx: f32, dy: f32| {
            [
                pt(12. - dx, 12. - dy),
                pt(12. + dx, 12. + dy),
                pt(12., 12.),
                pt(12. - dy, 12. + dx),
                pt(12. + dy, 12. - dx),
            ]
        };

        match self {
            Self::Search => {
                let n = quarter_steps(7.5);
                let step = 90. / n as f32;
                let lens = points(4 * n + 2, |i| match i {
                    0 => pt(21., 21.),
                    _ => polar(10.5, 10.5, 7.5, 45. + (i - 1) as f32 * step),
                });
                cx.stroke_polyline(lens, stroke, color)?;
            }
            Self::Clear => cx.stroke_polyline(cross(5.8, 5.8), stroke * 1.08, color)?,
            Self::Eye | Self::EyeOff => {
                // Mirror the upper lid through the center for the lower lid.
                let lid = |i: usize| {
                    let t = (i % 16) as f32 / 8. - 1.;
                    let sign = if i < 16 { 1. } else { -1. };
                    pt(
                        12. + sign * t * (12.25 - 2.25 * t * t),
                        12. - sign * 6.75 * (1. - t * t),
                    )
                };
                if self == Self::Eye {
                    let eye = points(32, lid);
                    let pupil = points(16, |i| polar(12., 12., 3., i as f32 * 22.5));
                    cx.stroke_contours([eye, pupil], stroke, color)?;
                } else {
                    let upper: [_; 12] = array::from_fn(|i| lid(i + 7));
                    let lower: [_; 12] = array::from_fn(|i| lid((i + 23) % 32));
                    let slash: [_; 11] = array::from_fn(|i| match i {
                        0 => pt(21., 21.),
                        1 => pt(3., 3.),
                        _ => polar(12., 12., 3., 225. - (i - 2) as f32 * 22.5),
                    });
                    cx.stroke_polyline(upper, stroke, color.clone())?;
                    cx.stroke_polyline(lower, stroke, color.clone())?;
                    cx.stroke_polyline(slash, stroke, color)?;
                }
            }
            Self::ResizeGrip => {
                cx.stroke_polyline([pt(6., 21.), pt(21., 6.)], stroke * 0.9, color.clone())?;
                cx.stroke_polyline([pt(14., 21.), pt(21., 14.)], stroke * 0.9, color)?;
            }
            Self::Check => cx.stroke_polyline(
                [pt(3.8, 12.3), pt(9.3, 17.8), pt(20.2, 6.4)],
                stroke * 1.22,
                color,
            )?,
            Self::Minus => cx.stroke_polyline([pt(5., 12.), pt(19., 12.)], stroke * 1.1, color)?,
            Self::Plus => cx.stroke_polyline(cross(7., 0.), stroke * 1.1, color)?,
            Self::ChevronDown => cx.stroke_polyline(
                [pt(6., 9.5), pt(12., 15.5), pt(18., 9.5)],
                stroke * 1.08,
                color,
            )?,
            Self::ChevronUp => cx.stroke_polyline(
                [pt(6., 14.5), pt(12., 8.5), pt(18., 14.5)],
                stroke * 1.08,
                color,
            )?,
            Self::ChevronLeft => cx.stroke_polyline(
                [pt(14.5, 6.), pt(8.5, 12.), pt(14.5, 18.)],
                stroke * 1.08,
                color,
            )?,
            Self::ChevronRight => cx.stroke_polyline(
                [pt(9.5, 6.), pt(15.5, 12.), pt(9.5, 18.)],
                stroke * 1.08,
                color,
            )?,
            Self::SidebarLeft => {
                let row_spacing = (2. / unit).clamp(3.25, 4.);
                let line = |y| Rc::<[Origin]>::from([pt(5.5, y), pt(6., y), pt(6.75, y)]);
                cx.stroke_contours(
                    [
                        rounded_rect([2.75, 4., 21.25, 20.], 3., 4),
                        Rc::from([pt(9., 4.), pt(9., 12.), pt(9., 20.)]),
                        line(5. + row_spacing),
                        line(5. + 2. * row_spacing),
                    ],
                    window_stroke,
                    color,
                )?;
            }
            Self::WindowMinimize => {
                cx.stroke_polyline([pt(3., 13.), pt(21., 13.)], window_stroke, color)?
            }
            Self::WindowMaximize => cx.stroke_polygon(
                rounded_rect([3., 3., 21., 21.], 2., 4),
                window_stroke,
                color,
            )?,
            Self::WindowRestore => {
                let back = rounded_rect([7., 3., 21., 17.], 2., 3);
                cx.stroke_polyline(back, window_stroke, color.clone())?;
                cx.stroke_polygon(
                    rounded_rect([3., 7., 17., 21.], 2., 4),
                    window_stroke,
                    color,
                )?;
            }
            Self::WindowClose => cx.stroke_polyline(cross(8., 8.), window_stroke, color)?,
            Self::Info | Self::CircleAlert => {
                ring(cx)?;
                let (dot, start, end) = if self == Self::Info {
                    (7.5, 11.5, 16.5)
                } else {
                    (16.5, 7.5, 12.5)
                };
                cx.fill_circle(pt(12., dot), stroke * 0.62, color.clone())?;
                cx.stroke_polyline([pt(12., start), pt(12., end)], stroke, color)?;
            }
            Self::CircleCheck => {
                ring(cx)?;
                cx.stroke_polyline([pt(7.8, 12.1), pt(10.7, 15.), pt(16.5, 9.1)], stroke, color)?;
            }
            Self::CircleX => {
                ring(cx)?;
                cx.stroke_polyline(cross(3.15, 3.15), stroke, color)?;
            }
            Self::Loader => {
                let count = 3 * quarter_steps(9.3);
                let step = 288. / count as f32;
                let arc = points(count + 1, |i| polar(12., 12., 9.3, -18. + i as f32 * step));
                cx.stroke_polyline(arc, stroke * 1.1, color)?;
            }
            Self::Calendar => {
                let pin = |x| Rc::<[Origin]>::from([pt(x, 2.), pt(x, 4.5), pt(x, 6.5)]);
                cx.stroke_contours(
                    [
                        rounded_rect([3., 4.5, 21., 21.], 3., 4),
                        Rc::from([pt(3., 9.5), pt(12., 9.5), pt(21., 9.5)]),
                        pin(7.5),
                        pin(16.5),
                    ],
                    stroke,
                    color.clone(),
                )?;
                cx.fill_circle(pt(16., 15.5), px(1.85 * unit), color)?;
            }
        }
        Ok(())
    }
}

fn points(count: usize, at: impl Fn(usize) -> Origin) -> Rc<[Origin]> {
    (0..count).map(at).collect()
}
