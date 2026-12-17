use super::{
    BLOCK_SIZE, CollisionIndex, Contact, Hitbox, Interval, Shape, coordinates, difference,
    rect_distance_sq,
};
use solor::{
    Pixels,
    layout::{Origin, Size},
    px,
};

impl<Id: Copy> CollisionIndex<Id> {
    /// Finds shapes under a world point at the end of the step. Includes circle
    /// boundaries and the left and top edges of rectangles.
    pub fn at_point(&self, point: Origin, groups: u32) -> impl Iterator<Item = Id> + '_ {
        let p = coordinates(point);
        self.candidates(p, p, groups)
            .filter_map(move |(_, id, body)| {
                let [x, y] = difference(p, body.end());
                let inside = match body.shape {
                    Shape::Rect(size) => {
                        (0.0..f64::from(size.width)).contains(&x)
                            && (0.0..f64::from(size.height)).contains(&y)
                    }
                    Shape::Circle(r) => x * x + y * y <= f64::from(r).powi(2),
                };
                inside.then_some(id)
            })
    }

    /// Finds shapes sharing positive area with a world rectangle at the end of
    /// the step. A shape matches if any of its groups are in `groups`.
    pub fn in_rect(
        &self,
        origin: Origin,
        size: Size,
        groups: u32,
    ) -> impl Iterator<Item = Id> + '_ {
        let min = coordinates(origin);
        let max = [
            min[0] + f64::from(size.width),
            min[1] + f64::from(size.height),
        ];
        let valid = max[0] > min[0] && max[1] > min[1];
        self.candidates(min, max, if valid { groups } else { 0 })
            .filter_map(move |(_, id, body)| {
                let [x, y] = body.end();
                let overlap = match body.shape {
                    Shape::Rect(size) => {
                        x < max[0]
                            && y < max[1]
                            && x + f64::from(size.width) > min[0]
                            && y + f64::from(size.height) > min[1]
                    }
                    Shape::Circle(r) => rect_distance_sq([x, y], min, max) < f64::from(r).powi(2),
                };
                overlap.then_some(id)
            })
    }

    /// Yields matching IDs and their shortest distance from `center` at step end.
    /// Shapes containing the point have distance zero. The radius is inclusive.
    /// Results follow spatial traversal order, not distance order.
    pub fn nearby(
        &self,
        center: Origin,
        radius: Pixels,
        groups: u32,
    ) -> impl Iterator<Item = (Id, Pixels)> + '_ {
        let groups = if radius.is_extent() { groups } else { 0 };
        let radius = f64::from(radius);
        let point = coordinates(center);
        self.candidates(point.map(|v| v - radius), point.map(|v| v + radius), groups)
            .filter_map(move |(_, id, body)| {
                let offset = difference(point, body.end());
                let (distance_sq, padding) = match body.shape {
                    Shape::Rect(size) => (
                        rect_distance_sq(offset, [0.; 2], [size.width.into(), size.height.into()]),
                        0.,
                    ),
                    Shape::Circle(r) => {
                        let [x, y] = offset;
                        (x * x + y * y, f64::from(r))
                    }
                };
                (distance_sq <= (radius + padding).powi(2))
                    .then(|| (id, px((distance_sq.sqrt() - padding).max(0.) as f32)))
            })
    }

    /// Returns the first shape hit during this step, accounting for both
    /// motions and collision masks. Rebuild order breaks ties.
    pub fn sweep(&self, body: Hitbox) -> Option<(Id, Contact)> {
        if !body.valid() {
            return None;
        }
        let (min, max) = body.bounds();
        self.nearest(min, max, body.mask, |other| body.sweep(other))
    }

    /// Casts a finite ray against matching shapes at the end of the step.
    /// Rebuild order breaks ties. Starting inside hits immediately.
    /// Grazing and zero-length rays miss.
    pub fn raycast(&self, from: Origin, to: Origin, groups: u32) -> Option<(Id, Contact)> {
        if from == to {
            return None;
        }
        let [x, y] = coordinates(from);
        let [u, v] = coordinates(to);
        if ![x, y, u, v].into_iter().all(f64::is_finite) {
            return None;
        }
        let delta = [u - x, v - y];
        self.nearest([x.min(u), y.min(v)], [x.max(u), y.max(v)], groups, |body| {
            let offset = difference([x, y], body.end());
            match body.shape {
                Shape::Rect(size) => Interval::rect(offset, delta, Size::default(), size),
                Shape::Circle(radius) => Interval::disk(offset, delta, radius.into()),
            }
        })
    }

    fn nearest(
        &self,
        min: [f64; 2],
        max: [f64; 2],
        groups: u32,
        test: impl Fn(&Hitbox) -> Option<Interval>,
    ) -> Option<(Id, Contact)> {
        self.candidates(min, max, groups)
            .filter_map(|(index, id, body)| Some((index, id, test(body)?)))
            .min_by(|a, b| a.2.entry.total_cmp(&b.2.entry).then(a.0.cmp(&b.0)))
            .map(|(_, id, hit)| (id, hit.contact()))
    }

    fn candidates(
        &self,
        min: [f64; 2],
        max: [f64; 2],
        groups: u32,
    ) -> impl Iterator<Item = (usize, Id, &Hitbox)> {
        let axis = self.axis;
        let cross = 1 - axis;
        // Prefix maxima locate the first possible block. Local maxima skip gaps
        // even when a single long sweep crosses the entire scene.
        let first = self
            .blocks
            .partition_point(|block| block.prefix_end < min[axis]);
        let end = if groups != 0 && min.into_iter().chain(max).all(f64::is_finite) {
            self.spans.partition_point(|s| s.min[axis] <= max[axis])
        } else {
            0
        };
        self.blocks[first..]
            .iter()
            .zip(self.spans[..end].chunks(BLOCK_SIZE).skip(first))
            .filter(move |(block, _)| block.end >= min[axis])
            .flat_map(|(_, spans)| spans)
            .filter_map(move |s| {
                if s.max[cross] < min[cross] || s.min[cross] > max[cross] || s.max[axis] < min[axis]
                {
                    return None;
                }
                let (id, body) = &self.boxes[s.index];
                (body.groups & groups != 0).then_some((s.index, *id, body))
            })
    }
}
