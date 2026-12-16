use super::{BLOCK_SIZE, CollisionIndex, Contact, Hitbox, Interval};
use solor::layout::{Origin, Size};

impl<Id: Copy> CollisionIndex<Id> {
    /// Finds boxes under a world point at the end of the step. Left and top edges
    /// are included. Pass `u32::MAX` to match all groups.
    pub fn at_point(&self, point: Origin, groups: u32) -> impl Iterator<Item = Id> + '_ {
        let p = coordinates(point);
        self.candidates(p, p, groups)
            .filter_map(move |(_, id, body)| {
                let x = p[0] - f64::from(body.end.x);
                let y = p[1] - f64::from(body.end.y);
                ((0.0..f64::from(body.size.width)).contains(&x)
                    && (0.0..f64::from(body.size.height)).contains(&y))
                .then_some(id)
            })
    }

    /// Finds boxes sharing positive area with a world rectangle at the end of the
    /// step. A box matches if any of its groups are in `groups`.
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
        self.candidates(min, max, groups)
            .filter_map(move |(_, id, body)| {
                let [x, y] = coordinates(body.end);
                (valid
                    && x < max[0]
                    && y < max[1]
                    && x + f64::from(body.size.width) > min[0]
                    && y + f64::from(body.size.height) > min[1])
                    .then_some(id)
            })
    }

    /// Casts a finite ray from `from` to `to` against matching boxes at the end of
    /// the step. Returns the nearest entry, breaking ties by rebuild order.
    /// Starting inside hits immediately. Grazing and zero-length rays miss.
    pub fn raycast(&self, from: Origin, to: Origin, groups: u32) -> Option<(Id, Contact)> {
        let [x, y] = coordinates(from);
        let [u, v] = coordinates(to);
        if from == to || ![x, y, u, v].into_iter().all(f64::is_finite) {
            return None;
        }
        self.candidates([x.min(u), y.min(v)], [x.max(u), y.max(v)], groups)
            .filter_map(|(index, id, body)| {
                let hit =
                    Interval::sweep(from, to, Size::default(), body.end, body.end, body.size)?;
                Some((index, id, hit))
            })
            .min_by(|a, b| a.2.entry.total_cmp(&b.2.entry).then(a.0.cmp(&b.0)))
            .map(|(_, id, hit)| (id, hit.contact()))
    }

    pub(super) fn candidates(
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

fn coordinates(point: Origin) -> [f64; 2] {
    [point.x.into(), point.y.into()]
}
