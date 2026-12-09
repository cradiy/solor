use anyhow::{Result, ensure};
use kurbo::{BezPath, PathEl, Point};
use solor::{Fill, FillRule, PaintContext, Pixels, layout::Origin, px};
use std::rc::Rc;

/// Interpolates corresponding closed SVG contours in a shared logical coordinate system.
#[derive(Clone, Debug)]
pub struct PathMorph {
    rings: Rc<[RingPair]>,
}

#[derive(Debug)]
struct RingPair {
    from: Rc<[Origin]>,
    to: Rc<[Origin]>,
}

impl PathMorph {
    /// Pairs subpaths of two SVG `d` attributes in declaration order. Author matching
    /// start points and winding. Tolerance controls curve flattening in logical pixels.
    /// Equal vertex counts preserve vertex correspondence. Otherwise both outlines
    /// are subdivided at their combined perimeter fractions, retaining every corner.
    pub fn from_svg(from: &str, to: &str, tolerance: Pixels) -> Result<Self> {
        ensure!(
            tolerance.get().is_finite() && tolerance.get() > 0.,
            "invalid morph tolerance"
        );
        let from = contours(from, tolerance)?;
        let to = contours(to, tolerance)?;
        ensure!(
            from.len() == to.len(),
            "morph endpoints need the same number of closed contours"
        );
        let rings = from
            .into_iter()
            .zip(to)
            .map(|(from, to)| {
                if from.points.len() == to.points.len() {
                    let vertices = |ring: Ring| ring.points.into_iter().map(origin).collect();
                    return RingPair {
                        from: vertices(from),
                        to: vertices(to),
                    };
                }
                let mut knots = from.knots[..from.points.len()].to_vec();
                knots.extend_from_slice(&to.knots[..to.points.len()]);
                knots.sort_unstable_by(f64::total_cmp);
                knots.dedup();
                let sample = |ring: &Ring| knots.iter().map(|&k| ring.sample(k)).collect();
                RingPair {
                    from: sample(&from),
                    to: sample(&to),
                }
            })
            .collect();
        Ok(Self { rings })
    }

    /// Fills the interpolated outline at a progress fraction from zero to one.
    pub fn fill(
        &self,
        cx: &mut PaintContext<'_>,
        progress: f32,
        fill: impl Into<Fill>,
        rule: FillRule,
    ) -> Result<()> {
        ensure!(progress.is_finite(), "nonfinite morph progress");
        let t = f64::from(progress.clamp(0., 1.));
        cx.fill_contours(
            self.rings.iter().map(|ring| {
                if t == 0. {
                    return ring.from.clone();
                }
                if t == 1. {
                    return ring.to.clone();
                }
                ring.from
                    .iter()
                    .zip(ring.to.iter())
                    .map(|(a, b)| {
                        let mix = |x: Pixels, y: Pixels| {
                            px((f64::from(x) * (1. - t) + f64::from(y) * t) as f32)
                        };
                        Origin {
                            x: mix(a.x, b.x),
                            y: mix(a.y, b.y),
                        }
                    })
                    .collect::<Rc<[_]>>()
            }),
            fill,
            rule,
        )
    }
}

struct Ring {
    points: Vec<Point>,
    knots: Vec<f64>,
}

impl Ring {
    fn new(mut points: Vec<Point>) -> Result<Self> {
        points.dedup();
        if points.first() == points.last() {
            points.pop();
        }
        ensure!(
            points.len() >= 3,
            "morph contour needs at least three vertices"
        );
        let mut knots = Vec::with_capacity(points.len() + 1);
        knots.push(0.);
        let mut total = 0.;
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            total += a.distance(b);
            knots.push(total);
        }
        ensure!(total.is_finite() && total > 0., "invalid morph perimeter");
        for knot in &mut knots {
            *knot /= total;
        }
        Ok(Self { points, knots })
    }

    fn sample(&self, k: f64) -> Origin {
        let i = self
            .knots
            .partition_point(|&v| v <= k)
            .saturating_sub(1)
            .min(self.points.len() - 1);
        let p = if k == self.knots[i] {
            self.points[i]
        } else {
            self.points[i].lerp(
                self.points[(i + 1) % self.points.len()],
                (k - self.knots[i]) / (self.knots[i + 1] - self.knots[i]),
            )
        };
        origin(p)
    }
}

fn origin(p: Point) -> Origin {
    Origin {
        x: px(p.x as f32),
        y: px(p.y as f32),
    }
}

fn contours(data: &str, tolerance: Pixels) -> Result<Vec<Ring>> {
    let path = BezPath::from_svg(data)?;
    ensure!(path.is_finite(), "nonfinite SVG path");
    ensure!(!path.elements().is_empty(), "empty morph path");
    path.elements()
        .split_inclusive(|el| matches!(el, PathEl::ClosePath))
        .map(|subpath| {
            let Some((PathEl::MoveTo(start), rest)) = subpath.split_first() else {
                anyhow::bail!("morph subpaths must start with a move");
            };
            ensure!(
                rest.last() == Some(&PathEl::ClosePath)
                    && !rest.iter().any(|el| matches!(el, PathEl::MoveTo(_))),
                "morph subpaths must be closed"
            );
            let mut points = vec![*start];
            kurbo::flatten(subpath.iter().copied(), tolerance.into(), |el| {
                if let PathEl::LineTo(p) = el {
                    points.push(p);
                }
            });
            Ring::new(points)
        })
        .collect()
}
