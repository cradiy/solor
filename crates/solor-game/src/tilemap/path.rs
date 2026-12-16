use super::Tilemap;
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
};

type Cell = (u32, u32);

/// Progress of a tile path search.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub enum PathStatus<'a> {
    /// More cells remain to explore.
    Searching,
    /// A shortest route in grid steps, including both endpoints.
    Found(&'a [(u32, u32)]),
    /// An endpoint is outside the map, blocked, or disconnected from the other.
    Unreachable,
}

/// A sparse A* search. Drop it to cancel the search and release its workspace.
pub struct PathSearch {
    columns: u32,
    rows: u32,
    goal: Cell,
    // Prefer the lower estimated total, then the longer known path on ties.
    open: BinaryHeap<(Reverse<u64>, u64, Cell)>,
    visited: HashMap<Cell, Option<Visit>>,
    path: Vec<Cell>,
}

struct Visit {
    cost: u64,
    parent: Cell,
}

impl Tilemap {
    /// Starts a four-way search between (column, row) pairs. Each step costs one.
    /// Supply terrain and a work budget through [`PathSearch::advance`].
    pub fn find_path(self, start: (u32, u32), goal: (u32, u32)) -> PathSearch {
        let mut open = BinaryHeap::new();
        if [start, goal]
            .iter()
            .all(|&(x, y)| x < self.columns && y < self.rows)
        {
            open.push((Reverse(distance(start, goal)), 0, start));
        }
        PathSearch {
            columns: self.columns,
            rows: self.rows,
            goal,
            open,
            visited: HashMap::new(),
            path: Vec::new(),
        }
    }
}

impl PathSearch {
    /// Processes at most `budget` queue entries, including superseded routes.
    /// The search caches blocked cells. Restart it when passability changes.
    pub fn advance(
        &mut self,
        budget: usize,
        mut blocked: impl FnMut(u32, u32) -> bool,
    ) -> PathStatus<'_> {
        if !self.path.is_empty() {
            return PathStatus::Found(&self.path);
        }
        for _ in 0..budget {
            let Some((_, cost, cell @ (x, y))) = self.open.pop() else {
                break;
            };
            if cost == 0 {
                if blocked(x, y) || (cell != self.goal && blocked(self.goal.0, self.goal.1)) {
                    return PathStatus::Unreachable;
                }
                self.visited
                    .insert(cell, Some(Visit { cost, parent: cell }));
            } else if self.visited[&cell].as_ref().is_none_or(|v| v.cost != cost) {
                continue;
            }
            if cell == self.goal {
                let mut current = cell;
                self.path.push(current);
                while let Some(visit) = &self.visited[&current] {
                    if visit.cost == 0 {
                        break;
                    }
                    current = visit.parent;
                    self.path.push(current);
                }
                self.path.reverse();
                return PathStatus::Found(&self.path);
            }

            for next @ (col, row) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if col >= self.columns || row >= self.rows {
                    continue;
                }
                let visit = self.visited.entry(next).or_insert_with(|| {
                    (next == self.goal || !blocked(col, row)).then_some(Visit {
                        cost: u64::MAX,
                        parent: cell,
                    })
                });
                if let Some(visit) = visit
                    && cost + 1 < visit.cost
                {
                    visit.cost = cost + 1;
                    visit.parent = cell;
                    let estimate = visit.cost + distance(next, self.goal);
                    self.open.push((Reverse(estimate), visit.cost, next));
                }
            }
        }
        if self.open.is_empty() {
            PathStatus::Unreachable
        } else {
            PathStatus::Searching
        }
    }
}

fn distance(a: Cell, b: Cell) -> u64 {
    u64::from(a.0.abs_diff(b.0)) + u64::from(a.1.abs_diff(b.1))
}
