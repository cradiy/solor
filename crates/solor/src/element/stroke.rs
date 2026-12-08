use crate::{Pixels, Result, layout::Origin, px};
use kurbo::{BezPath, PathEl, Shape};
use std::rc::Rc;

/// Shape drawn at the ends of an open contour.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineCap {
    /// A semicircle centered on the endpoint.
    #[default]
    Round,
    /// A flat edge at the endpoint.
    Butt,
    /// A flat edge extending half a stroke width past the endpoint.
    Square,
}

/// Shape of the outer corner between consecutive segments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum LineJoin {
    /// Connect the outer edges with a circular arc.
    #[default]
    Round,
    /// Connect the outer edges with a straight line.
    Bevel,
    /// Extend the outer edges to their intersection, beveling sharp corners beyond the limit.
    Miter {
        /// Maximum center-to-tip distance in multiples of half the stroke width (at least one).
        limit: f32,
    },
}

/// Geometry of a centered path stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// Full width in logical pixels.
    pub width: Pixels,
    /// End shape for open contours.
    pub cap: LineCap,
    /// Corner shape for both open and closed contours.
    pub join: LineJoin,
}

impl From<Pixels> for Stroke {
    fn from(width: Pixels) -> Self {
        Self {
            width,
            cap: LineCap::Round,
            join: LineJoin::Round,
        }
    }
}

impl Stroke {
    pub(super) fn validate(self) -> Result<()> {
        anyhow::ensure!(self.width.is_extent(), "invalid stroke width");
        if let LineJoin::Miter { limit } = self.join {
            anyhow::ensure!(limit.is_finite() && limit >= 1., "invalid miter limit");
        }
        Ok(())
    }

    pub(super) fn outlines(self, contours: &[Rc<[Origin]>], closed: bool) -> Vec<Vec<Origin>> {
        let cap = match self.cap {
            LineCap::Round => kurbo::Cap::Round,
            LineCap::Butt => kurbo::Cap::Butt,
            LineCap::Square => kurbo::Cap::Square,
        };
        let style = kurbo::Stroke::new(self.width.into()).with_caps(cap);
        let style = match self.join {
            LineJoin::Round => style.with_join(kurbo::Join::Round),
            LineJoin::Bevel => style.with_join(kurbo::Join::Bevel),
            LineJoin::Miter { limit } => style
                .with_join(kurbo::Join::Miter)
                .with_miter_limit(limit.into()),
        };
        // Keep subpixel accuracy at ordinary sizes and bound arc subdivision for very wide strokes.
        let tolerance = (f64::from(self.width) / 4096.).max(1. / 64.);
        let mut path = BezPath::new();
        let mut caps = BezPath::new();
        let point = |p: &Origin| (f64::from(p.x), f64::from(p.y));
        for contour in contours {
            let center = point(&contour[0]);
            if !closed && contour.iter().all(|p| *p == contour[0]) {
                let r = style.width * 0.5;
                match self.cap {
                    LineCap::Round => {
                        caps.extend(kurbo::Circle::new(center, r).path_elements(tolerance))
                    }
                    LineCap::Square => caps.extend(
                        kurbo::Rect::new(center.0 - r, center.1 - r, center.0 + r, center.1 + r)
                            .path_elements(tolerance),
                    ),
                    LineCap::Butt => {}
                }
                continue;
            }
            path.move_to(center);
            for p in &contour[1..] {
                path.line_to(point(p));
            }
            if closed {
                path.close_path();
            }
        }
        let mut outline = kurbo::stroke(path, &style, &Default::default(), tolerance);
        outline.extend(caps);
        let mut rings = Vec::new();
        let origin = |p: kurbo::Point| Origin {
            x: px(p.x as f32),
            y: px(p.y as f32),
        };
        kurbo::flatten(outline, tolerance, |el| match el {
            PathEl::MoveTo(p) => rings.push(vec![origin(p)]),
            PathEl::LineTo(p) => rings
                .last_mut()
                .expect("path starts with a move")
                .push(origin(p)),
            PathEl::ClosePath => {}
            _ => unreachable!("flatten emits line segments"),
        });
        rings
    }
}
