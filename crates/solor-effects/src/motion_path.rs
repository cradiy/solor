use anyhow::{Result, ensure};
use kurbo::{CubicBez, ParamCurve, ParamCurveExtrema, PathEl, Point};
use solor::{Pixels, layout::Origin, px};
use std::rc::Rc;

/// A single route in local logical pixels with distances measured at construction.
#[derive(Clone, Debug)]
pub struct MotionPath {
    points: Rc<[Origin]>,
    distances: Rc<[f64]>,
    headings: Option<Rc<[[f32; 2]]>>,
}

/// Position and forward direction along a motion path.
#[derive(Clone, Copy, Debug)]
pub struct PathPose {
    /// Position relative to the route's origin.
    pub position: Origin,
    /// Clockwise angle from the positive x axis, in degrees.
    pub heading: f32,
}

impl MotionPath {
    /// Measures a polyline. Consecutive duplicate vertices are ignored.
    pub fn new(points: impl IntoIterator<Item = Origin>) -> Result<Self> {
        let mut vertices: Vec<Origin> = Vec::new();
        let mut distances = Vec::new();
        let mut distance = 0.;
        for p in points {
            ensure!(
                p.x.get().is_finite() && p.y.get().is_finite(),
                "nonfinite path vertex"
            );
            if let Some(prev) = vertices.last() {
                if *prev == p {
                    continue;
                }
                distance +=
                    (f64::from(p.x) - f64::from(prev.x)).hypot(f64::from(p.y) - f64::from(prev.y));
            }
            vertices.push(p);
            distances.push(distance);
        }
        ensure!(
            vertices.len() >= 2,
            "motion path needs two distinct vertices"
        );
        Ok(Self {
            points: vertices.into(),
            distances: distances.into(),
            headings: None,
        })
    }

    /// Measures connected cubic Béziers. Each triple contains two controls and an endpoint.
    /// Tolerance sets the flattening accuracy in logical pixels.
    pub fn cubic(
        start: Origin,
        segments: impl IntoIterator<Item = [Origin; 3]>,
        tolerance: Pixels,
    ) -> Result<Self> {
        let point = |p: Origin| -> Result<Point> {
            ensure!(
                p.x.get().is_finite() && p.y.get().is_finite(),
                "nonfinite path vertex"
            );
            Ok(Point::new(p.x.into(), p.y.into()))
        };
        ensure!(
            tolerance.get().is_finite() && tolerance.get() > 0.,
            "invalid path tolerance"
        );
        let mut from = point(start)?;
        let mut vertices = vec![start];
        let mut headings = Vec::new();
        for [a, b, end] in segments {
            let curve = CubicBez::new(from, point(a)?, point(b)?, point(end)?);
            from = curve.p3;
            // Preserve reversals even when the whole curve lies on a straight line.
            for range in curve.extrema_ranges() {
                let piece = curve.subsegment(range);
                let begin = vertices.len() - 1;
                kurbo::flatten(
                    [
                        PathEl::MoveTo(piece.p0),
                        PathEl::CurveTo(piece.p1, piece.p2, piece.p3),
                    ],
                    tolerance.into(),
                    |el| {
                        if let PathEl::LineTo(p) = el {
                            let next = Origin {
                                x: px(p.x as f32),
                                y: px(p.y as f32),
                            };
                            if vertices.last() != Some(&next) {
                                vertices.push(next);
                            }
                        }
                    },
                );
                let points = &vertices[begin..];
                if points.len() < 2 {
                    continue;
                }
                let first = endpoint_heading(piece.p0, [piece.p1, piece.p2, piece.p3]);
                let last = endpoint_heading(piece.p3, [piece.p2, piece.p1, piece.p0]) + 180.;
                let mut heading = first;
                for (i, pair) in points.windows(2).enumerate() {
                    let next = if let Some(&after) = points.get(i + 2) {
                        let before = bearing(pair[0], pair[1]);
                        before + angle_delta(before, bearing(pair[1], after)) * 0.5
                    } else {
                        last
                    };
                    headings.push([heading, angle_delta(heading, next)]);
                    heading = next;
                }
            }
        }
        let mut path = Self::new(vertices)?;
        path.headings = Some(headings.into());
        Ok(path)
    }

    /// Shares the measured polyline for drawing the track in the same coordinate space.
    pub fn points(&self) -> Rc<[Origin]> {
        self.points.clone()
    }

    /// Samples a fraction of the total distance, clamped to the endpoints.
    /// At an interior vertex the heading follows the outgoing segment.
    pub fn sample(&self, progress: f32) -> PathPose {
        let last = self.points.len() - 1;
        let distance = f64::from(if progress.is_nan() {
            0.
        } else {
            progress.clamp(0., 1.)
        }) * self.distances[last];
        let end = self
            .distances
            .partition_point(|&d| d <= distance)
            .clamp(1, last);
        let start = end - 1;
        let a = self.points[start];
        let b = self.points[end];
        let dx = f64::from(b.x) - f64::from(a.x);
        let dy = f64::from(b.y) - f64::from(a.y);
        let t = (distance - self.distances[start]) / (self.distances[end] - self.distances[start]);
        let position = if distance == self.distances[last] {
            b
        } else {
            Origin {
                x: px((f64::from(a.x) + dx * t) as f32),
                y: px((f64::from(a.y) + dy * t) as f32),
            }
        };
        PathPose {
            position,
            heading: match &self.headings {
                Some(angles) => angles[start][0] + angles[start][1] * t as f32,
                None => bearing(a, b),
            },
        }
    }
}

fn bearing(a: Origin, b: Origin) -> f32 {
    (f64::from(b.y) - f64::from(a.y))
        .atan2(f64::from(b.x) - f64::from(a.x))
        .to_degrees() as f32
}

fn endpoint_heading(endpoint: Point, controls: [Point; 3]) -> f32 {
    controls
        .into_iter()
        .find(|&p| p != endpoint)
        .map_or(0., |p| {
            (p.y - endpoint.y).atan2(p.x - endpoint.x).to_degrees() as f32
        })
}

fn angle_delta(a: f32, b: f32) -> f32 {
    (b - a + 180.).rem_euclid(360.) - 180.
}
