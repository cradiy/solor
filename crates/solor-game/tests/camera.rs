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

#[test]
fn zoom_reuses_the_cursor_anchor_across_changes_in_fit_and_letterboxing() {
    let start = camera().view(size(300., 100.)).unwrap();
    let cursor = point(90.25, 75.5);
    let world = start.screen_to_world(cursor).unwrap();
    let anchor = start.anchor_at(cursor);
    let mut camera = camera();
    for (content, zoom) in [
        (size(300., 100.), 2.25),
        (size(125., 161.), 2.75),
        (size(220., 110.), 3.),
    ] {
        camera = camera.zoom(zoom);
        let center = camera.view(content).unwrap().center_for(anchor);
        camera = camera.centered_at(center);
        let projected = camera.view(content).unwrap().world_to_screen(world);
        assert!((projected.x - cursor.x).get().abs() < 0.0001);
        assert!((projected.y - cursor.y).get().abs() < 0.0001);
    }
}

#[test]
fn captured_drag_can_leave_the_viewport_and_return_at_a_different_zoom() {
    let content = size(300., 100.);
    let start = camera().view(content).unwrap();
    let grab = point(100., 70.);
    let world = start.screen_to_world(grab).unwrap();
    let outside = point(-30., 120.);
    let center = start.center_for(start.anchor_at(grab).moved_to(outside));
    let dragged = camera().centered_at(center).view(content).unwrap();
    assert_eq!(dragged.world_to_screen(world), outside);
    let target = point(160., 40.);
    let zoomed = camera().zoom(4.);
    let anchor = dragged.anchor_at(outside).moved_to(target);
    let center = zoomed.view(content).unwrap().center_for(anchor);
    let end = zoomed.centered_at(center).view(content).unwrap();
    assert_eq!(end.screen_to_world(target), Some(world));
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

#[test]
fn a_stationary_cursor_tracks_camera_motion_and_accepted_viewport_changes() -> Result<()> {
    #[derive(Default)]
    struct Hover {
        center: Origin,
        target: Option<Origin>,
    }

    impl Game for Hover {
        type Action = ();
        type Event = ();

        fn update(&mut self, cx: &mut UpdateContext<Self>) {
            self.target = cx.input.cursor_at(camera().centered_at(self.center));
        }

        fn draw(&self, _: &mut DrawContext) -> Result<()> {
            Ok(())
        }
    }

    let mut ui = Ui::new();
    let scene = ui.context().signal(Hover::default());
    let view = ui.mount(game(scene).p(px(10.)).track_cursor())?;
    ui.flush()?;
    let resize = |ui: &mut Ui, width| -> Result<()> {
        ui.layout(view, size(width, 120.))?;
        let frame = ui.record_frame(view)?;
        ui.accept_pointer_frame(frame.into_pointer_frame())
    };
    resize(&mut ui, 320.)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    let mouse = PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: point(64., 24.),
        modifiers: Default::default(),
    };
    ui.dispatch_pointer(view, PointerInput::Move(mouse))?;
    ui.dispatch_frame(view, Duration::from_millis(20))?;
    assert_eq!(ui.context().read(scene)?.target, Some(point(-24., -9.)));

    ui.context()
        .update_in_place(scene, |s| s.center = point(30., 20.))?;
    ui.dispatch_frame(view, Duration::from_millis(40))?;
    assert_eq!(ui.context().read(scene)?.target, Some(point(6., 11.)));
    resize(&mut ui, 440.)?;
    ui.dispatch_frame(view, Duration::from_millis(60))?;
    assert_eq!(ui.context().read(scene)?.target, None);
    resize(&mut ui, 320.)?;
    ui.dispatch_frame(view, Duration::from_millis(80))?;
    assert_eq!(ui.context().read(scene)?.target, Some(point(6., 11.)));
    ui.dispatch_pointer(view, PointerInput::Leave(mouse.id))?;
    ui.dispatch_frame(view, Duration::from_millis(100))?;
    assert_eq!(ui.context().read(scene)?.target, None);
    Ok(())
}
