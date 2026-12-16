//! Platform movement at fixed simulation rates.
use solor::{
    layout::{Origin, Size},
    px,
};
use solor_game::{PlatformerConfig, PlatformerController, PlatformerInput, TileCollision, Tilemap};

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn map() -> Tilemap {
    Tilemap::new(
        20,
        12,
        Size {
            width: px(16.),
            height: px(16.),
        },
    )
    .unwrap()
}

fn spawn(x: f32, y: f32) -> PlatformerController {
    PlatformerController::new(
        point(x, y),
        Size {
            width: px(10.),
            height: px(16.),
        },
        PlatformerConfig::default(),
    )
    .unwrap()
}

const WALK: PlatformerInput = PlatformerInput {
    horizontal: 1.,
    jump_pressed: false,
    jump_held: false,
    drop_through: false,
};
const JUMP: PlatformerInput = PlatformerInput {
    horizontal: 0.,
    jump_pressed: true,
    jump_held: true,
    drop_through: false,
};

#[test]
fn leaving_a_ledge_allows_one_late_jump_within_the_grace_period() {
    let ledge = |x, y| x < 3 && y == 6;
    let mut player = spawn(36., 80.);
    player.step(map(), 0.01, WALK, ledge).unwrap();
    assert!(player.grounded());
    for _ in 0..30 {
        if !player.grounded() {
            break;
        }
        player.step(map(), 0.01, WALK, ledge).unwrap();
    }
    assert!(player.origin().x >= px(48.) && !player.grounded());
    let mut late = player.clone();
    for _ in 0..5 {
        player.step(map(), 0.01, WALK, ledge).unwrap();
    }
    player.step(map(), 0.01, JUMP, ledge).unwrap();
    let speed = player.velocity().y;
    assert!(speed < px(0.));
    player.step(map(), 0.01, JUMP, ledge).unwrap();
    assert!(player.velocity().y > speed);
    for _ in 0..12 {
        late.step(map(), 0.01, WALK, ledge).unwrap();
    }
    late.step(map(), 0.01, JUMP, ledge).unwrap();
    assert!(late.velocity().y > px(0.));
}

#[test]
fn early_press_launches_once_on_landing_and_releasing_cuts_height() {
    let floor = |_, y| y == 8;
    let mut player = spawn(20., 110.);
    let held = PlatformerInput {
        jump_pressed: false,
        ..JUMP
    };
    player.step(map(), 0.01, JUMP, floor).unwrap();
    assert!(player.velocity().y > px(0.));
    for _ in 0..10 {
        if player.grounded() {
            break;
        }
        player.step(map(), 0.01, held, floor).unwrap();
    }
    assert!(player.grounded());
    let mut interrupted = player.clone();
    interrupted.clear_buffered_jump();
    interrupted.step(map(), 0.01, held, floor).unwrap();
    assert!(interrupted.grounded());

    let mut short = player.clone();
    for _ in 0..40 {
        player.step(map(), 0.01, held, floor).unwrap();
        short
            .step(map(), 0.01, PlatformerInput::default(), floor)
            .unwrap();
    }
    assert!(player.origin().y < px(53.) && short.origin().y > px(90.));
    for _ in 0..55 {
        player.step(map(), 0.01, held, floor).unwrap();
    }
    assert!(player.grounded());
    assert_eq!(player.origin(), point(20., 112.));
}

#[test]
fn drop_only_skips_the_supporting_row_and_a_jump_can_pass_back_through_it() {
    let levels = |_, y| match y {
        4 | 6 => TileCollision::OneWay,
        8 => TileCollision::Solid,
        _ => TileCollision::Empty,
    };
    for hz in [60, 120, 144] {
        let dt = 1. / hz as f32;
        let mut player = spawn(32., 48.);
        player
            .step(
                map(),
                dt,
                PlatformerInput {
                    drop_through: true,
                    ..Default::default()
                },
                levels,
            )
            .unwrap();
        for _ in 0..hz / 2 {
            player.step(map(), dt, Default::default(), levels).unwrap();
        }
        assert_eq!(player.origin(), point(32., 80.));
        for i in 0..hz {
            player
                .step(
                    map(),
                    dt,
                    PlatformerInput {
                        jump_pressed: i == 0,
                        ..JUMP
                    },
                    levels,
                )
                .unwrap();
        }
        assert!(player.grounded());
        assert_eq!(player.origin(), point(32., 48.));
    }
}
