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
