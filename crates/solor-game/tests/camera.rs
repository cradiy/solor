//! World projection, scoped clipping and pointer input from accepted frames.
use anyhow::Result;
use solor::{
    Draw, Styled, Ui,
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px, rgb,
};
use solor_game::{Camera2D, DrawContext, Game, UpdateContext, game};
use std::time::Duration;

fn point(x: f32, y: f32) -> Origin {
    Origin { x: px(x), y: px(y) }
}

fn size(w: f32, h: f32) -> Size {
    Size {
        width: px(w),
        height: px(h),
    }
}

fn camera() -> Camera2D {
    Camera2D::fit(px(100.), px(50.))
        .centered_at(point(-10., 20.))
        .zoom(2.)
}

#[test]
fn panning_and_zoom_preserve_the_frame_and_exclude_letterbox_bars() {
    let view = camera().view(size(300., 100.)).unwrap();
    assert_eq!(view.world_to_screen(point(-10., 20.)), point(150., 50.));
    let target = point(-23.25, 21.125);
    assert_eq!(
        view.screen_to_world(view.world_to_screen(target)),
        Some(target)
    );
    assert_eq!(view.screen_to_world(point(50., 0.)), Some(point(-35., 7.5)));
    assert!(view.screen_to_world(point(49.9, 50.)).is_none());
    assert!(view.screen_to_world(point(250., 50.)).is_none());
    let tall = camera().view(size(125., 201.)).unwrap();
    assert_eq!(
        tall.screen_to_world(point(0., 69.25)),
        Some(point(-35., 7.5))
    );
    assert!(tall.screen_to_world(point(0., 69.)).is_none());
    assert!(tall.screen_to_world(point(0., 131.75)).is_none());
}

#[derive(Default)]
struct Picking(Vec<Option<Origin>>);

impl Game for Picking {
    type Action = ();
    type Event = ();

    fn update(&mut self, cx: &mut UpdateContext<Self>) {
        if cx.input.pressed(()) {
            self.0.push(cx.input.pressed_at((), camera()));
        }
    }

    fn draw(&self, cx: &mut DrawContext) -> Result<()> {
        cx.with_camera(camera(), |world| {
            world.fill_rect(point(-40., 10.), size(10., 8.), rgb(0xffaa88))
        })?;
        cx.fill_rect(Origin::default(), size(8., 8.), rgb(0x228844))
    }
}

#[test]
fn a_tap_uses_the_painted_content_even_if_resized_before_the_next_step() -> Result<()> {
    let mut ui = Ui::new();
    let world = ui.context().signal(Picking::default());
    let view = ui.mount(
        game(world)
            .p(px(10.))
            .bind(PointerButton::Primary, ())
            .auto_focus(),
    )?;
    ui.flush()?;
    ui.layout(view, size(320., 120.))?;
    let (draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    let Draw::Fill {
        origin,
        size: extent,
        clip: Some(clip),
        ..
    } = &draws[0]
    else {
        panic!("expected clipped game rectangle")
    };
    assert_eq!(*origin, point(40., 20.));
    assert_eq!(*extent, size(40., 32.));
    assert_eq!(clip.x, Some(px(60.)..px(260.)));
    assert_eq!(clip.y, Some(px(10.)..px(110.)));
    let hud_clip = draws[1].content_clip().unwrap();
    assert_eq!(hud_clip.x, Some(px(0.)..px(320.)));
    assert_eq!(hud_clip.y, Some(px(0.)..px(120.)));

    ui.dispatch_frame(view, Duration::ZERO)?;
    let tap = |ui: &mut Ui, position| -> Result<()> {
        let touch = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Touch,
            position,
            modifiers: Default::default(),
        };
        ui.dispatch_pointer(view, PointerInput::Down(touch, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(touch, PointerButton::Primary))?;
        Ok(())
    };
    tap(&mut ui, point(55., 24.))?;
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    tap(&mut ui, point(64., 24.))?;
    ui.flush()?;
    ui.layout(view, size(180., 300.))?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    ui.dispatch_frame(view, Duration::from_millis(40))?;
    assert_eq!(ui.context().read(world)?.0, [None, Some(point(-34., 11.))]);
    Ok(())
}
