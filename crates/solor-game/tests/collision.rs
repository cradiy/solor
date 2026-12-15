//! Continuous motion against solid tiles in world space.
use solor::{
    layout::{Origin, Size},
    px,
};
use solor_game::Tilemap;

fn at(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn size(w: f32, h: f32) -> Size {
    Size {
        width: px(w),
        height: px(h),
    }
}

#[test]
fn fast_motion_hits_the_nearest_tile_from_either_side() {
    let map = Tilemap::new(100_000, 100_000, size(8., 5.))
        .unwrap()
        .at(at(-20., -10.));
    let solid = |x, y| y == 1 && matches!(x, 1 | 4);
    let body = size(3., 8.);
    let right = map
        .move_and_slide(at(-48., -12.), body, at(500., 0.), solid)
        .unwrap();
    assert_eq!(right.origin, at(-15., -12.));
    assert_eq!(right.hit_x, Some((1, 1)));
    let left = map
        .move_and_slide(at(70., -12.), body, at(-500., 0.), solid)
        .unwrap();
    assert_eq!(left.origin, at(20., -12.));
    assert_eq!(left.hit_x, Some((4, 1)));
    assert!(
        map.move_and_slide(at(19., -12.), body, at(1., 0.), solid)
            .is_none()
    );
}

#[test]
fn diagonal_sweep_slides_across_seams_until_a_second_wall() {
    let map = Tilemap::new(100, 100, size(10., 10.)).unwrap();
    let wall = |x, y| x == 3 || y == 6;
    let body = size(4., 4.);
    let slide = map
        .move_and_slide(at(2., 2.), body, at(40., 40.), wall)
        .unwrap();
    assert_eq!(slide.origin, at(26., 42.));
    assert_eq!(slide.hit_x, Some((3, 2)));
    assert_eq!(slide.hit_y, None);
    let stop = map
        .move_and_slide(slide.origin, body, at(20., 20.), wall)
        .unwrap();
    assert_eq!(stop.origin, at(26., 56.));
    assert_eq!(stop.hit_y, Some((2, 6)));
    let away = map
        .move_and_slide(stop.origin, body, at(-10., -10.), wall)
        .unwrap();
    assert_eq!(away.origin, at(16., 46.));
}

#[test]
fn an_isolated_corner_blocks_a_direct_hit_but_allows_grazing() {
    let map = Tilemap::new(10, 10, size(10., 10.)).unwrap();
    let obstacle = |x, y| (x, y) == (2, 2);
    let body = size(5., 5.);
    let stop = map
        .move_and_slide(at(40., 40.), body, at(-36., -36.), obstacle)
        .unwrap();
    assert_eq!(stop.origin, at(30., 30.));
    assert_eq!((stop.hit_x, stop.hit_y), (Some((2, 2)), Some((2, 2))));
    let pass = map
        .move_and_slide(at(-14., 1.), body, at(100., 100.), obstacle)
        .unwrap();
    assert_eq!(pass.origin, at(86., 101.));
}

#[test]
fn a_fractional_contact_can_slide_on_the_following_step() {
    let map = Tilemap::new(20, 20, size(1., 1.)).unwrap();
    let body = size(0.1, 0.9);
    let wall = |x, _| x == 8;
    // The rounded endpoint of 7 + 0.9 would put the far edge just inside the wall.
    let mut pos = at(7., 0.);
    for _ in 0..12 {
        let step = map.move_and_slide(pos, body, at(0.9, 0.5), wall).unwrap();
        assert_eq!(step.hit_x.map(|cell| cell.0), Some(8));
        pos = step.origin;
    }
    assert!(f64::from(pos.x) + f64::from(body.width) <= 8.);
    assert_eq!(pos.y, px(6.));
}
