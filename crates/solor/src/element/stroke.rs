use crate::{FillRule, Pixels, Result, layout::Origin, px};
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

/// Side of a filled boundary occupied by a one-sided stroke.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrokeSide {
    /// Draw within the filled region.
    Inside,
    /// Draw in the surrounding space, including holes.
    Outside,
}

/// Repeating dash pattern applied along the length of a [`Stroke`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StrokeDash {
    segments: [Pixels; 4],
    len: u8,
    offset: Pixels,
}

impl StrokeDash {
    /// Creates an alternating `dash` and `gap` pattern starting at offset zero.
    pub const fn new(dash: Pixels, gap: Pixels) -> Self {
        Self {
            segments: [dash, gap, px(0.), px(0.)],
            len: 2,
            offset: px(0.),
        }
    }

    /// Creates a dash pattern from 1 to 4 non-negative segments with positive total length.
    pub fn from_pattern(pattern: &[Pixels]) -> Result<Self> {
        anyhow::ensure!(
            (1..=4).contains(&pattern.len()),
            "dash pattern must contain 1 to 4 segments"
        );
        let mut segments = [px(0.); 4];
        for (slot, &value) in segments.iter_mut().zip(pattern.iter()) {
            slot_check(value)?;
            *slot = value;
        }
        let dash = Self {
            segments,
            len: pattern.len() as u8,
            offset: px(0.),
        };
        dash.validate()?;
        Ok(dash)
    }

    /// Shifts the starting phase along the path in logical pixels.
    pub const fn with_offset(mut self, offset: Pixels) -> Self {
        self.offset = offset;
        self
    }

    /// Active dash/gap segment lengths in logical pixels.
    pub fn segments(&self) -> &[Pixels] {
        &self.segments[..self.len as usize]
    }

    /// Starting phase offset along the path in logical pixels.
    pub const fn offset(&self) -> Pixels {
        self.offset
    }

    pub(super) fn validate(self) -> Result<()> {
        anyhow::ensure!(self.offset.get().is_finite(), "invalid dash offset");
        anyhow::ensure!(
            (1..=4).contains(&self.len),
            "dash pattern must contain 1 to 4 segments"
        );
        let mut sum = 0.0_f64;
        for &seg in self.segments() {
            slot_check(seg)?;
            sum += f64::from(seg);
        }
        anyhow::ensure!(sum > 0.0, "dash pattern must have positive total length");
        Ok(())
    }
}

fn slot_check(value: Pixels) -> Result<()> {
    let raw = value.get();
    anyhow::ensure!(
        raw.is_finite() && raw >= 0.0,
        "dash segments must be finite and non-negative"
    );
    Ok(())
}

/// Geometry of a path stroke.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    /// Full width in logical pixels.
    pub width: Pixels,
    /// End shape for open contours.
    pub cap: LineCap,
    /// Corner shape for both open and closed contours.
    pub join: LineJoin,
    /// Optional repeating dash pattern along the path.
    pub dash: Option<StrokeDash>,
}

impl From<Pixels> for Stroke {
    fn from(width: Pixels) -> Self {
        Self::new(width)
    }
}

impl Stroke {
    /// Creates a solid stroke of `width` with round caps and joins.
    pub const fn new(width: Pixels) -> Self {
        Self {
            width,
            cap: LineCap::Round,
            join: LineJoin::Round,
            dash: None,
        }
    }

    /// Sets the cap style for open contour endpoints and dash ends.
    pub const fn with_cap(mut self, cap: LineCap) -> Self {
        self.cap = cap;
        self
    }

    /// Sets the corner join style between consecutive segments.
    pub const fn with_join(mut self, join: LineJoin) -> Self {
        self.join = join;
        self
    }

    /// Applies an explicit [`StrokeDash`] pattern along the path.
    pub const fn with_dash(mut self, dash: StrokeDash) -> Self {
        self.dash = Some(dash);
        self
    }

    /// Applies an alternating `dash` / `gap` pattern along the path.
    pub const fn dashed(mut self, dash: Pixels, gap: Pixels) -> Self {
        self.dash = Some(StrokeDash::new(dash, gap));
        self
    }

    pub(super) fn validate(self) -> Result<()> {
        anyhow::ensure!(self.width.is_extent(), "invalid stroke width");
        if let LineJoin::Miter { limit } = self.join {
            anyhow::ensure!(limit.is_finite() && limit >= 1., "invalid miter limit");
        }
        if let Some(dash) = self.dash {
            dash.validate()?;
        }
        Ok(())
    }

    pub(super) fn aligned_outlines(
        self,
        contours: &[Rc<[Origin]>],
        side: StrokeSide,
        rule: FillRule,
    ) -> Result<Vec<Vec<Origin>>> {
        use i_overlay::{
            core::{fill_rule::FillRule as Winding, overlay_rule::OverlayRule},
            float::{simplify::SimplifyShape, single::SingleFloatOverlay},
        };

        let coords = |p: &Origin| [f64::from(p.x), f64::from(p.y)];
        let origin = |[x, y]: [f64; 2]| Origin {
            x: px(x as f32),
            y: px(y as f32),
        };
        let rings: Vec<Vec<_>> = contours
            .iter()
            .map(|r| r.iter().map(coords).collect())
            .collect();
        let shape = rings.simplify_shape(match rule {
            FillRule::EvenOdd => Winding::EvenOdd,
            FillRule::NonZero => Winding::NonZero,
        });
        if shape.is_empty() {
            return Ok(Vec::new());
        }
        let boundary = shape
            .iter()
            .flatten()
            .map(|r| r.iter().copied().map(origin).collect())
            .collect::<Vec<_>>();
        let wide = Self {
            width: self.width * 2.,
            ..self
        };
        wide.validate()?;
        let outlines = wide.outlines(&boundary, true);
        let band = outlines
            .iter()
            .map(|r| r.iter().map(coords).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        anyhow::ensure!(
            band.iter().flatten().flatten().all(|v| v.is_finite()),
            "invalid stroke outline"
        );
        let operation = match side {
            StrokeSide::Inside => OverlayRule::Intersect,
            StrokeSide::Outside => OverlayRule::Difference,
        };
        Ok(band
            .overlay(&shape, operation, Winding::NonZero)
            .into_iter()
            .flatten()
            .map(|r| r.into_iter().map(origin).collect())
            .collect())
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
        let style = if let Some(dash) = self.dash {
            let mut buf = [0.0_f64; 4];
            let segs = dash.segments();
            for (dst, &src) in buf.iter_mut().zip(segs.iter()) {
                *dst = f64::from(src);
            }
            style.with_dashes(f64::from(dash.offset()), &buf[..segs.len()])
        } else {
            style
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
