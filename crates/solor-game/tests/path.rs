//! Budgeted tile routing on sparse worlds.
use solor::{layout::Size, px};
use solor_game::{PathStatus, Tilemap};
use std::collections::HashSet;

fn grid(columns: u32, rows: u32) -> Tilemap {
    Tilemap::new(
        columns,
        rows,
        Size {
            width: px(8.),
            height: px(5.),
        },
    )
    .unwrap()
}

#[test]
fn detour_resumes_across_ticks_without_rechecking_terrain() {
    let map = grid(9, 7);
    let mut search = map.find_path((1, 1), (7, 1));
    let mut seen = HashSet::new();
    let mut wall = |x, y| {
        assert!(x < 9 && y < 7 && seen.insert((x, y)));
        x == 4 && y != 5
    };
    assert_eq!(search.advance(1, &mut wall), PathStatus::Searching);
    let path = loop {
        match search.advance(3, &mut wall) {
            PathStatus::Searching => continue,
            PathStatus::Found(path) => break path,
            PathStatus::Unreachable => panic!("there is a gap at (4, 5)"),
        }
    };
    assert_eq!(path.first(), Some(&(1, 1)));
    assert_eq!(path.last(), Some(&(7, 1)));
    assert_eq!(path.len(), 15);
    assert!(path.contains(&(4, 5)));
    assert!(
        path.windows(2)
            .all(|w| w[0].0.abs_diff(w[1].0) + w[0].1.abs_diff(w[1].1) == 1)
    );
    let mut single = map.find_path((1, 1), (7, 1));
    assert_eq!(
        single.advance(100, |x, y| x == 4 && y != 5),
        PathStatus::Found(path)
    );
}

#[test]
fn endpoints_and_corner_blockers_respect_map_bounds() {
    let map = grid(2, 2);
    assert_eq!(
        map.find_path((0, 0), (1, 1)).advance(8, |x, y| x != y),
        PathStatus::Unreachable
    );
    assert_eq!(
        map.find_path((0, 0), (1, 1))
            .advance(8, |x, y| (x, y) == (1, 1)),
        PathStatus::Unreachable
    );
    assert_eq!(
        map.find_path((1, 1), (1, 1)).advance(1, |_, _| false),
        PathStatus::Found(&[(1, 1)])
    );
    assert_eq!(
        map.find_path((0, 0), (2, 1))
            .advance(8, |_, _| unreachable!()),
        PathStatus::Unreachable
    );
}

#[test]
fn a_short_route_at_the_edge_of_a_large_map_stays_local() {
    let end = u32::MAX - 1;
    let mut search = grid(u32::MAX, u32::MAX).find_path((end, end), (end - 4, end));
    let mut visits = 0;
    let status = search.advance(5, |x, y| {
        visits += 1;
        assert!(x >= end - 4 && y >= end - 1);
        false
    });
    assert!(matches!(status, PathStatus::Found(cells) if cells.len()==5));
    assert!(visits <= 10);
}
