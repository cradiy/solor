//! Continuous motion against solid tiles, rectangles and circles.
use solor::{
    layout::{Origin, Size},
    px,
};
use solor_game::{
    CollisionIndex, Contact,
    ContactEvent::{Enter, Exit, Stay},
    ContactTracker, Hitbox, TileCollision, Tilemap,
};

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
fn circles_cross_between_steps_with_opposite_contact_normals() {
    let a = Hitbox::circle(at(-10., 3.), px(2.)).moving_by(at(16., 4.));
    let b = Hitbox::circle(at(0., 0.), px(3.)).moving_by(at(-8., 4.));
    let hit = a.contact(b).unwrap();
    assert_eq!(hit.time, 0.25);
    assert_eq!(hit.normal, [-0.8, 0.6]);
    let reverse = b.contact(a).unwrap();
    assert_eq!(reverse.time, hit.time);
    assert_eq!(reverse.normal, [0.8, -0.6]);

    let sweep = |y| Hitbox::circle(at(-1e9, y), px(2.)).moving_by(at(2e9, 0.));
    let target = Hitbox::circle(at(0., 0.), px(3.));
    assert_eq!(sweep(3.).contact(target).unwrap().normal, [-0.8, 0.6]);
    assert!(sweep(5.).contact(target).is_none());
    assert!(sweep(5.01).contact(target).is_none());
}

#[test]
fn circle_contacts_distinguish_approach_from_separation_and_overlap() {
    let circle = |x| Hitbox::circle(at(x, 0.), px(1.));
    let target = circle(2.);
    assert!(circle(0.).moving_by(at(-1., 0.)).contact(target).is_none());
    assert!(circle(0.).moving_by(at(0., 1.)).contact(target).is_none());
    let right = |x| circle(x).moving_by(at(1., 0.)).contact(target);
    assert_eq!(right(0.).unwrap().time, 0.);
    assert_eq!(right(-1.).unwrap().time, 1.);
    assert!(right(-1.1).is_none());
    let overlap = circle(1.).moving_by(at(-4., 0.)).contact(target).unwrap();
    assert_eq!(overlap.time, 0.);
    assert_eq!(overlap.normal, [-1., 0.]);
    assert_eq!(target.contact(target).unwrap().normal, [0.; 2]);
}

#[test]
fn a_swept_circle_hits_the_corner_arc_and_misses_its_empty_margin() {
    let wall = Hitbox::new(at(10., 10.), size(8., 4.));
    let sweep = |y, dx| {
        Hitbox::circle(at(0., y), px(5.))
            .moving_by(at(dx, 0.))
            .contact(wall)
    };
    assert!(sweep(6., 6.).is_none());
    assert!(sweep(5., 25.).is_none());
    let hit = sweep(7., 12.).unwrap();
    assert_eq!(hit.time, 0.5);
    assert_eq!(hit.normal, [-0.8, -0.6]);
    let hit = Hitbox::circle(at(21., 20.), px(5.))
        .moving_by(at(0., -2.))
        .contact(wall)
        .unwrap();
    assert_eq!(hit.time, 1.);
    assert_eq!(hit.normal, [0.6, 0.8]);
}

#[test]
fn a_platform_can_cross_a_circle_between_ticks() {
    let ball = Hitbox::circle(at(8., 6.), px(2.));
    let platform = Hitbox::new(at(4., 14.), size(12., 1.)).moving_by(at(2., -20.));
    let hit = ball.moving_by(at(2., 4.)).contact(platform).unwrap();
    assert_eq!(hit.time, 0.25);
    assert_eq!(hit.normal, [0., -1.]);

    let ledge = Hitbox::new(at(4., 8.), size(12., 4.));
    assert!(ball.moving_by(at(3., -1.)).contact(ledge).is_none());
    let inside = Hitbox::circle(at(8., 11.), px(2.)).contact(ledge).unwrap();
    assert_eq!(inside.time, 0.);
    assert_eq!(inside.normal, [0., 1.]);

    let vertex = Hitbox::circle(at(16., 8.), px(2.));
    let normal = vertex.contact(ledge).unwrap().normal;
    assert_eq!(ledge.contact(vertex).unwrap().normal, normal.map(|n| -n));
}

#[test]
fn sweeping_the_index_filters_both_groups_and_orders_hits_before_rounding() {
    let ball = Hitbox::circle(at(-1e9, 0.), px(2.))
        .moving_by(at(2e9, 0.))
        .belongs_to(2)
        .collides_with(4);
    let wall = |x| {
        Hitbox::new(at(x, -2.), size(1., 4.))
            .belongs_to(4)
            .collides_with(2)
    };
    let mut index = CollisionIndex::default();
    index.rebuild([
        ("hidden", wall(-20.).belongs_to(8)),
        ("ignored", wall(-10.).collides_with(1)),
        ("far", wall(2.)),
        ("near", wall(1.)),
        ("tie", wall(1.)),
    ]);
    let (id, hit) = index.sweep(ball).unwrap();
    assert_eq!(id, "near");
    assert_eq!(hit.normal, [-1., 0.]);
    assert_eq!(hit.time, 0.5);

    let pickup = Hitbox::circle(at(0., 0.), px(2.)).belongs_to(4);
    assert!(ball.contact(pickup).is_some());
    assert!(ball.contact(pickup.collides_with(1)).is_none());
}

#[test]
fn a_mixed_index_uses_the_circle_outline_and_final_pose_for_queries() {
    let mut index = CollisionIndex::default();
    let circle = Hitbox::circle(at(-30., 10.), px(5.)).moving_by(at(40., 0.));
    let wall = Hitbox::new(at(18., 0.), size(2., 20.));
    index.rebuild([("wall", wall), ("ball", circle)]);
    let all = u32::MAX;
    assert_eq!(index.at_point(at(7., 6.), all).next(), Some("ball"));
    assert_eq!(index.at_point(at(6., 6.), all).next(), None);
    assert_eq!(index.at_point(at(-30., 10.), all).next(), None);
    assert_eq!(index.in_rect(at(4., 4.), size(3., 2.), all).next(), None);
    assert_eq!(
        index.in_rect(at(4., 4.), size(3., 3.), all).next(),
        Some("ball")
    );
    let (id, hit) = index.raycast(at(0., 7.), at(24., 7.), all).unwrap();
    assert_eq!(id, "ball");
    assert_eq!(hit.time, 0.25);
    assert_eq!(hit.normal, [-0.8, -0.6]);
    assert_eq!(
        index.raycast(at(0., 5.), at(24., 5.), all).unwrap().0,
        "wall"
    );

    for probe in [
        Hitbox::new(at(0., 10.), size(1., 1.)),
        Hitbox::circle(at(0., 10.), px(1.)),
    ] {
        assert_eq!(
            index.sweep(probe),
            Some(("ball", probe.contact(circle).unwrap()))
        );
    }
}

#[test]
fn nearby_measures_distance_to_final_shapes_including_tangencies() {
    let mut index = CollisionIndex::default();
    index.rebuild([
        ("corner", Hitbox::new(at(3., 4.), size(40., 1.))),
        ("beyond", Hitbox::new(at(-6., 4.), size(2., 2.))),
        (
            "moving",
            Hitbox::circle(at(0., 0.), px(2.)).moving_by(at(-7., 0.)),
        ),
        ("inside", Hitbox::circle(at(1., 1.), px(2.))),
        ("edge", Hitbox::new(at(-2., -2.), size(2., 2.))),
        ("hidden", Hitbox::circle(at(0., 0.), px(1.)).belongs_to(2)),
    ]);
    let within = |radius| {
        let mut matches: Vec<_> = index.nearby(at(0., 0.), px(radius), 1).collect();
        matches.sort_unstable_by_key(|&(id, _)| id);
        matches
    };
    assert_eq!(within(0.), [("edge", px(0.)), ("inside", px(0.))]);
    assert_eq!(
        within(5.),
        [
            ("corner", px(5.)),
            ("edge", px(0.)),
            ("inside", px(0.)),
            ("moving", px(5.))
        ]
    );
    assert_eq!(within(4.99), within(0.));
}

#[test]
fn tracker_reports_arc_entry_and_exit_on_a_single_pass() {
    let mut index = CollisionIndex::default();
    let mut tracker = ContactTracker::default();
    let wall = Hitbox::new(at(10., 10.), size(4., 8.));
    let ball = Hitbox::circle(at(0., 7.), px(5.)).moving_by(at(24., 0.));
    index.rebuild([(2, wall), (1, ball)]);
    let hit = index.contacts().next().unwrap().2;
    assert_eq!(hit.normal, [0.8, 0.6]);
    assert_eq!(
        tracker.update(&index).collect::<Vec<_>>(),
        [
            (
                1,
                2,
                Enter(Contact {
                    time: 0.25,
                    normal: [-0.8, -0.6]
                })
            ),
            (1, 2, Exit { time: 0.75 }),
        ]
    );
    assert_eq!(tracker.update(&CollisionIndex::default()).next(), None);
}

#[test]
fn tracker_keeps_an_endpoint_hit_across_reordering_and_shape_changes() {
    let mut index = CollisionIndex::default();
    let mut tracker = ContactTracker::default();
    let ball = |x| Hitbox::circle(at(x, 7.), px(5.));
    let wall = (2, Hitbox::new(at(10., 10.), size(4., 8.)));
    index.rebuild([(1, ball(0.).moving_by(at(6., 0.))), wall]);
    assert_eq!(
        tracker.update(&index).collect::<Vec<_>>(),
        [(
            1,
            2,
            Enter(Contact {
                time: 1.,
                normal: [-0.8, -0.6]
            })
        ),]
    );
    index.rebuild([wall, (1, ball(6.).moving_by(at(4., 0.)))]);
    assert_eq!(tracker.update(&index).collect::<Vec<_>>(), [(1, 2, Stay)]);
    index.rebuild([
        (1, ball(10.)),
        (2, Hitbox::circle(at(8., 7.), px(1.)).moving_by(at(-8., 0.))),
    ]);
    assert_eq!(
        tracker.update(&index).collect::<Vec<_>>(),
        [(1, 2, Exit { time: 0.5 })]
    );
}

#[test]
fn one_way_tiles_catch_a_fall_but_leave_the_sides_and_underside_open() {
    let map = Tilemap::new(8, 8, size(10., 10.)).unwrap();
    let move_body = |from, delta| {
        map.move_and_slide(from, size(4., 4.), delta, |x, y| match (x, y) {
            (2..=4, 3) => TileCollision::OneWay,
            (_, 6) => TileCollision::Solid,
            _ => TileCollision::Empty,
        })
        .unwrap()
    };
    let up = move_body(at(24., 52.), at(0., -50.));
    assert_eq!(up.origin, at(24., 2.));
    let down = move_body(up.origin, at(0., 100.));
    assert_eq!(down.origin, at(24., 26.));
    assert_eq!(down.hit_y, Some((2, 3)));
    assert_eq!(move_body(at(10., 32.), at(14., 0.)).origin, at(24., 32.));
    assert_eq!(move_body(at(24., 32.), at(0., 80.)).origin, at(24., 56.));
    let corner = move_body(at(10., 20.), at(12., 12.));
    assert_eq!(corner.origin, at(22., 26.));
    assert_eq!(corner.hit_x, None);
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

#[test]
fn moving_boxes_can_cross_and_separate_between_steps() {
    let body = |x| Hitbox::new(at(x, 0.), size(4., 6.));
    let left = body(-10.).moving_by(at(24., 2.));
    let right = body(10.).moving_by(at(-8., 2.));
    assert_eq!(
        left.contact(right),
        Some(Contact {
            time: 0.5,
            normal: [-1., 0.]
        })
    );
    assert_eq!(
        right.contact(left),
        Some(Contact {
            time: 0.5,
            normal: [1., 0.]
        })
    );
    assert_eq!(
        left.contact(body(18.)),
        Some(Contact {
            time: 1.,
            normal: [-1., 0.]
        })
    );
    assert_eq!(left.contact(body(10.).moving_by(at(24., 2.))), None);
}

#[test]
fn contact_distinguishes_penetration_approach_and_grazing() {
    let body = |x, y| Hitbox::new(at(x, y), size(5., 5.));
    let target = body(20., 20.);
    assert_eq!(
        body(19., 22.).contact(target),
        Some(Contact {
            time: 0.,
            normal: [0., 0.]
        })
    );
    assert_eq!(
        body(15., 20.).moving_by(at(3., 0.)).contact(target),
        Some(Contact {
            time: 0.,
            normal: [-1., 0.]
        })
    );
    assert_eq!(body(15., 20.).moving_by(at(-3., 0.)).contact(target), None);
    assert_eq!(body(15., 20.).moving_by(at(0., 5.)).contact(target), None);
    assert_eq!(body(0., 10.).moving_by(at(30., 30.)).contact(target), None);
    assert_eq!(
        body(35., 35.).moving_by(at(-20., -20.)).contact(target),
        Some(Contact {
            time: 0.5,
            normal: [1., 1.]
        })
    );
}

#[test]
fn pickup_requires_mutual_group_access_on_each_step() {
    const PLAYER: u32 = 1;
    const PICKUP: u32 = 1 << 1;
    const WALL: u32 = 1 << 2;
    const GLOWING: u32 = 1 << 3;

    let body = |x| Hitbox::new(at(x, 0.), size(4., 4.));
    let player = body(0.)
        .belongs_to(PLAYER)
        .collides_with(PICKUP | WALL)
        .moving_by(at(32., 0.));
    let star = body(12.).belongs_to(GLOWING | PICKUP).collides_with(PLAYER);
    let wall = body(28.).belongs_to(WALL);
    let mut index = CollisionIndex::default();
    let mut contacts = |star| {
        index.rebuild([("star", star), ("player", player), ("wall", wall)]);
        let mut hits: Vec<_> = index.contacts().collect();
        hits.sort_by(|a, b| a.2.time.total_cmp(&b.2.time));
        hits
    };

    let pickup = star.contact(player).unwrap();
    assert_eq!(pickup.time, 0.25);
    assert_eq!(pickup.normal, [1., 0.]);
    let stop = ("player", "wall", player.contact(wall).unwrap());
    assert_eq!(contacts(star), [("star", "player", pickup), stop]);

    for hidden in [
        star.belongs_to(GLOWING),
        star.collides_with(PICKUP),
        star.collides_with(0),
    ] {
        assert_eq!(player.contact(hidden), None);
        assert_eq!(contacts(hidden), [stop]);
    }
}

#[test]
fn rebuilding_the_index_preserves_pair_orientation_and_reports_each_contact_once() {
    let mut index = CollisionIndex::default();
    for (n, width, height) in [(93, 200, 24), (57, 20, 180), (8, 2, 2), (0, 1, 1)] {
        let bodies: Vec<_> = (0..n)
            .map(|i| {
                let x = (i * 41 % width) as f32 - 64.;
                let y = (i * 73 % height) as f32 - 45.;
                let dx = (i * 53 % 47) as f32 - 23.;
                let dy = (i * 17 % 31) as f32 - 15.;
                (
                    1000 - i,
                    if i % 3 == 0 {
                        Hitbox::circle(at(x, y), px(5.))
                    } else {
                        Hitbox::new(at(x, y), size(7., 9.))
                    }
                    .moving_by(at(dx, dy)),
                )
            })
            .collect();
        let mut expected = Vec::new();
        for (i, &(id, a)) in bodies.iter().enumerate() {
            for &(other, b) in &bodies[i + 1..] {
                if let Some(contact) = a.contact(b) {
                    expected.push((id, other, contact));
                }
            }
        }
        index.rebuild(bodies);
        let mut actual: Vec<_> = index.contacts().collect();
        actual.sort_unstable_by_key(|&(a, b, _)| std::cmp::Reverse((a, b)));
        assert_eq!(actual, expected);
    }
}

#[test]
fn tracker_orders_crossings_by_time_and_keeps_normals_relative_to_the_lower_id() {
    let body = |x| Hitbox::new(at(x, 0.), size(4., 4.));
    let mut index = CollisionIndex::default();
    let mut tracker = ContactTracker::default();
    index.rebuild([
        (2, body(8.)),
        (3, body(24.)),
        (1, body(32.).moving_by(at(-32., 0.))),
    ]);
    let enter = |time| {
        Enter(Contact {
            time,
            normal: [1., 0.],
        })
    };
    assert_eq!(
        tracker.update(&index).collect::<Vec<_>>(),
        [
            (1, 3, enter(0.125)),
            (1, 3, Exit { time: 0.375 }),
            (1, 2, enter(0.625)),
            (1, 2, Exit { time: 0.875 }),
        ]
    );
    index.rebuild([]);
    assert_eq!(tracker.update(&index).next(), None);
}

#[test]
fn tracker_follows_ids_through_reordering_filter_changes_and_removal() {
    let body = Hitbox::new(at(0., 0.), size(4., 4.));
    let player = (1, body.belongs_to(1).collides_with(2));
    let zone = body.belongs_to(2).collides_with(1);
    let mut index = CollisionIndex::default();
    let mut tracker = ContactTracker::default();
    index.rebuild([(3, zone), player, (2, zone)]);
    assert!(matches!(
        tracker.update(&index).next(),
        Some((1, 2, Enter(_)))
    ));
    index.rebuild([player, (2, zone), (3, zone)]);
    assert_eq!(
        tracker.update(&index).collect::<Vec<_>>(),
        [(1, 2, Stay), (1, 3, Stay)]
    );
    index.rebuild([
        (3, zone.collides_with(0)),
        player,
        (2, zone.moving_by(at(8., 0.))),
    ]);
    assert_eq!(
        tracker.update(&index).collect::<Vec<_>>(),
        [(1, 3, Exit { time: 0. }), (1, 2, Exit { time: 0.5 })]
    );
    index.rebuild([player, (3, zone)]);
    assert!(matches!(
        tracker.update(&index).next(),
        Some((1, 3, Enter(_)))
    ));
    index.rebuild([player]);
    assert_eq!(
        tracker.update(&index).collect::<Vec<_>>(),
        [(1, 3, Exit { time: 0. })]
    );
    assert_eq!(tracker.update(&index).next(), None);
}

#[test]
fn spatial_queries_pick_the_final_pose_and_respect_shared_edges_and_groups() {
    let mut index = CollisionIndex::default();
    let body = |x| Hitbox::new(at(x, -4.), size(8., 8.));
    index.rebuild([
        (1, body(-100.).moving_by(at(100., 0.))),
        (2, body(8.).belongs_to(2).collides_with(2)),
        (3, body(4.).belongs_to(4 | 8)),
    ]);

    let pick = |x, y, mask| index.at_point(at(x, y), mask).collect::<Vec<_>>();
    assert!(pick(-50., 0., u32::MAX).is_empty());
    assert_eq!(pick(0., -4., u32::MAX), [1]);
    assert_eq!(pick(8., 0., 1 | 2), [2]);
    assert_eq!(pick(8., 0., 8), [3]);
    assert!(pick(6., 4., u32::MAX).is_empty());
    let area = |x, w| {
        index
            .in_rect(at(x, -2.), size(w, 4.), 1 | 2)
            .collect::<Vec<_>>()
    };
    assert!(area(-50., 50.).is_empty());
    assert!(area(1., 0.).is_empty());
    assert_eq!(area(8., 0.25), [2]);
    assert_eq!(area(7.75, 0.5).len(), 2);
}

#[test]
fn raycast_uses_nearest_entry_with_input_order_for_ties() {
    let body = |y| Hitbox::new(at(0., y), size(4., 4.));
    let mut index = CollisionIndex::default();
    index.rebuild([
        ("far", body(4.)),
        ("near", body(16.).belongs_to(2)),
        ("tied", body(-32.).moving_by(at(0., 48.)).belongs_to(2)),
    ]);
    let cast = |x, y, groups| index.raycast(at(x, 28.), at(x, y), groups);
    let hit = |time| Contact {
        time,
        normal: [0., 1.],
    };
    assert_eq!(cast(2., -4., u32::MAX), Some(("near", hit(0.25))));
    assert_eq!(cast(2., 8., 1), Some(("far", hit(1.))));
    assert_eq!(cast(2., 9., 1), None);
    assert_eq!(cast(0., -4., 2), None);
    assert_eq!(index.raycast(at(2., 5.), at(2., 5.), 1), None);
    assert_eq!(
        index.raycast(at(2., 5.), at(2., 15.), 1),
        Some((
            "far",
            Contact {
                time: 0.,
                normal: [0., 0.]
            }
        ))
    );
}

#[test]
fn queries_find_long_spans_beyond_intervening_boxes_and_follow_rebuilds() {
    let mut index = CollisionIndex::default();
    let bridge = Hitbox::new(at(-5., 0.), size(1000., 4.));
    let posts = (1..=150).map(|id| (id, Hitbox::new(at(id as f32 * 6., 0.), size(2., 4.))));
    index.rebuild([(0, bridge)].into_iter().chain(posts));
    let mut hits: Vec<_> = index.at_point(at(901., 1.), 1).collect();
    hits.sort_unstable();
    assert_eq!(hits, [0, 150]);
    index.rebuild([(7, Hitbox::new(at(900., 0.), size(3., 4.)))]);
    assert_eq!(index.at_point(at(901., 1.), 1).collect::<Vec<_>>(), [7]);
    index.rebuild([]);
    assert_eq!(index.at_point(at(901., 1.), 1).next(), None);
}

#[test]
fn tile_rays_clip_to_the_map_and_stop_at_the_first_solid_cell() {
    let map = Tilemap::new(4, 3, size(8., 5.)).unwrap().at(at(-20., -10.));
    let mut visits = Vec::new();
    let hit = map.raycast(at(44., -2.), at(-84., -2.), |x, y| {
        visits.push((x, y));
        x <= 2
    });
    assert_eq!(visits, [(3, 1), (2, 1)]);
    assert_eq!(
        hit,
        Some((
            (2, 1),
            Contact {
                time: 0.3125,
                normal: [1., 0.]
            }
        ))
    );

    let solid = |x, y| (x, y) == (2, 1);
    assert_eq!(
        map.raycast(at(-4., -2.), at(2., -2.), solid).unwrap().1,
        Contact {
            time: 0.,
            normal: [-1., 0.]
        }
    );
    assert_eq!(
        map.raycast(at(-1., -2.), at(2., -2.), solid).unwrap().1,
        Contact {
            time: 0.,
            normal: [0., 0.]
        }
    );
    assert_eq!(
        map.raycast(at(-1., 5.), at(-1., 0.), solid).unwrap().1,
        Contact {
            time: 1.,
            normal: [0., 1.]
        }
    );
}

#[test]
fn tile_rays_cross_corners_without_visiting_grazed_neighbors() {
    let map = Tilemap::new(100_000, 100_000, size(1.5, 0.75)).unwrap();
    let mut visits = Vec::new();
    let hit = map.raycast(at(-6., -3.), at(18., 9.), |x, y| {
        visits.push((x, y));
        x != y || x == 4
    });
    assert_eq!(visits, [(0, 0), (1, 1), (2, 2), (3, 3), (4, 4)]);
    assert_eq!(
        hit,
        Some((
            (4, 4),
            Contact {
                time: 0.5,
                normal: [-1., -1.]
            }
        ))
    );
    let all = |_, _| true;
    assert_eq!(map.raycast(at(1.5, 1.), at(1.5, 14.), all), None);
    assert_eq!(map.raycast(at(-1., 1.), at(1., -1.), all), None);
    assert_eq!(map.raycast(at(1., 1.), at(1., 1.), all), None);
}
