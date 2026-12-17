//! Interactions between the table rails, elastic collisions and pointer grabs.
#[path = "../examples/kinetic/table/physics.rs"]
mod physics;

use physics::{Body, step};

fn ball(x: f32, speed: f32) -> Body {
    Body {
        center: [x, 50.],
        velocity: [speed, 0.],
        dragged: false,
    }
}

#[test]
fn rail_bounce_and_chain_reaction_finish_in_one_tick_in_either_order() {
    let initial = [ball(6., -360.), ball(17., 0.), ball(28., 0.)];
    for order in [[0, 1, 2], [2, 1, 0], [1, 2, 0]] {
        let mut balls = order.map(|i| initial[i]);
        assert_eq!(step(&mut balls, [100.; 2], 5., 1. / 60.), 3);
        for (body, i) in balls.iter().zip(order) {
            assert!((body.center[0] - [7., 18., 30.][i]).abs() < 0.0001);
            assert_eq!(body.velocity[0], [0., 0., 360.][i]);
        }
    }
}

#[test]
fn pinning_a_ball_against_a_rail_leaves_other_balls_in_motion() {
    let mut balls = [ball(83., 500.), ball(95., 0.), ball(20., 100.)];
    balls[0].dragged = true;
    assert_eq!(step(&mut balls, [100.; 2], 5., 0.01), 2);
    balls[0].velocity = [0.; 2];
    assert_eq!(step(&mut balls, [100.; 2], 5., 0.01), 0);
    assert_eq!(balls[1].velocity, [0.; 2]);
    assert_eq!(balls[2].center, [22., 50.]);
}

#[test]
fn a_symmetric_split_preserves_momentum_and_energy() {
    let mut balls = [ball(30., 300.), ball(40., 0.), ball(40., 0.)];
    balls[1].center[1] -= 6.;
    balls[2].center[1] += 6.;
    assert_eq!(step(&mut balls, [100.; 2], 5., 0.01), 2);
    let [[vx, vy], [ax, ay], [bx, by]] = balls.map(|b| b.velocity);
    assert!(vy.abs() < 0.001, "striker drifted by {vy} px/s");
    assert!(ay < 0. && (ay + by).abs() < 0.001 && (ax - bx).abs() < 0.001);
    assert!((vx + ax + bx - 300.).abs() < 0.001);
    let energy: f32 = balls.iter().flat_map(|b| b.velocity).map(|v| v * v).sum();
    assert!((energy - 300. * 300.).abs() < 0.1);
}

#[test]
fn both_rails_bounce_at_the_end_of_a_tick() {
    let mut balls = [Body {
        center: [90.; 2],
        velocity: [100.; 2],
        dragged: false,
    }];
    assert_eq!(step(&mut balls, [100.; 2], 5., 0.05), 2);
    assert_eq!(balls[0].velocity, [-100.; 2]);
}

#[test]
fn table_coordinates_preserve_simultaneous_and_sequential_hits() {
    let width = 780.;
    let position = |x: f32| x / width * width;
    for (right, hits) in [(208., 2), (208.01, 3)] {
        let mut balls = [
            ball(position(100.), 360.),
            ball(position(154.), 0.),
            ball(position(right), -360.),
        ];
        assert_eq!(step(&mut balls, [width, 400.], 26., 1. / 120.), hits);
        assert_eq!(balls.map(|b| b.velocity[0]), [-360., 0., 360.]);
    }
}

#[test]
fn releasing_a_compressed_row_at_a_rail_separates_it_in_one_tick() {
    for held in [false, true] {
        for mirrored in [false, true] {
            let at = |x| if mirrored { 100. - x } else { x };
            let mut balls = [75., 79., 83., 87., 91., 95.].map(|x| ball(at(x), 0.));
            balls[5].dragged = held;
            assert_eq!(step(&mut balls, [100.; 2], 5., 1. / 120.), 0);
            for (body, x) in balls.iter().zip([45., 55., 65., 75., 85., 95.]) {
                assert!((body.center[0] - at(x)).abs() < 0.001);
                assert_eq!(body.velocity, [0.; 2]);
            }
        }
    }
}

#[test]
fn a_rail_correction_preserves_velocity_back_into_the_table() {
    let mut balls = [ball(5., 60.), ball(12., 120.)];
    assert_eq!(step(&mut balls, [100.; 2], 5., 1. / 120.), 0);
    assert_eq!(balls.map(|b| b.velocity[0]), [60., 120.]);
    assert!(balls[1].center[0] - balls[0].center[0] >= 9.999);
}

#[test]
fn a_fast_drag_pushes_a_row_in_contact_order() {
    for direction in [-1., 1.] {
        let at = |x| if direction > 0. { x } else { 100. - x };
        let mut balls = [10., 30., 55.].map(|x| ball(at(x), 0.));
        balls[0].dragged = true;
        balls[0].velocity[0] = direction * 4800.;
        assert_eq!(step(&mut balls, [100.; 2], 5., 1. / 120.), 2);
        for (body, x) in balls.iter().zip([50., 60., 70.]) {
            assert!(
                (body.center[0] - at(x)).abs() < 0.001,
                "{:?}",
                balls.map(|b| b.center[0])
            );
        }
        for body in &balls[1..] {
            let speed = body.velocity[0] * direction;
            assert!(speed > 0. && speed <= 440.001);
        }
    }
}
