//! Integration tests for [`ScrollArea`], [`ThemedScrollbar`], and scrollable overlay widgets.
use anyhow::Result;
use solor::{
    Draw, Edges, Fill, ListScrollHandle, Rgba, ScrollHandle, SharedString, Styled, Ui, ViewId,
    component, div,
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample, ScrollDelta},
    px, rgb,
    semantics::Role,
    text, uniform_list,
};
use solor_widgets::{
    Button, ControlSize, Dialog, DropdownMenu, MenuItem, Popover, ScrollArea, ScrollAreaAxis,
    ScrollbarMode, ScrollbarVisibility, Select, SelectOption, ThemedScrollbar,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn submit(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<Vec<Draw>> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(draws)
}

fn is_thumb_draw(draw: &Draw, color: Rgba) -> Option<(Origin, Size)> {
    match draw {
        Draw::Fill {
            origin,
            size,
            fill: Fill::Solid(c),
            ..
        } if *c == color => Some((*origin, *size)),
        _ => None,
    }
}

fn has_thin_vertical_thumb(draws: &[Draw]) -> bool {
    draws.iter().any(|d| match d {
        Draw::Fill {
            size, corner_radii, ..
        } => size.width == px(3.0) && size.height >= px(20.0) && corner_radii.top_left == px(1.5),
        Draw::Group { draws, .. } => has_thin_vertical_thumb(draws),
        _ => false,
    })
}

#[test]
fn scroll_area_variants_and_style_hooks_build_cleanly() -> Result<()> {
    for variant in ["default", "thin", "classic"] {
        for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
            let _area = ScrollArea::new(div())
                .variant(variant)
                .size(size)
                .style_with(|s| {
                    s.viewport_padding = Edges::all(px(8.0));
                    s.track_size = px(10.0);
                    s.thumb_radius = px(4.0);
                    s.corner_bg = Rgba::new(0, 0, 0, 0);
                });

            let handle = ScrollHandle::new();
            let _bar = ThemedScrollbar::vertical(&handle)
                .variant(variant)
                .size(size)
                .style_with(|s| {
                    s.thumb_min_length = px(16.0);
                });
        }
    }

    Ok(())
}

#[test]
fn scroll_area_overlay_paints_drags_pages_and_passes_clicks_when_fit() -> Result<()> {
    let thumb_color = rgb(0x3366aa);
    let mut ui = Ui::new();
    let handle = ScrollHandle::new();
    let content_height = ui.context().signal(px(80.0));
    let clicks = ui.context().signal(0usize);
    let tracked = handle.clone();
    let view = ui.mount(component(move |_| {
        ScrollArea::new(
            div()
                .w_full()
                .h(content_height)
                .flex()
                .flex_row()
                .justify_end()
                .items_start()
                .child(
                    Button::new("Edge Action")
                        .on_press(move |cx| cx.update_in_place(clicks, |n| *n += 1)),
                ),
        )
        .scroll_handle(&tracked)
        .mode(ScrollbarMode::Overlay)
        .w_full()
        .h_full()
        .style_with(move |s| {
            s.thumb_bg_rest = thumb_color;
            s.thumb_bg_hover = rgb(0x225599);
            s.thumb_bg_drag = rgb(0x114488);
        })
    }))?;

    // Content fits (80px inside 160px): no thumb draws, and clicking under the overlay track fires the button!
    let draws = submit(&mut ui, view, 200.0, 160.0)?;
    assert!(
        !draws
            .iter()
            .any(|d| is_thumb_draw(d, thumb_color).is_some())
    );
    let right_click = mouse_sample(1, 193.0, 16.0);
    ui.dispatch_pointer(view, PointerInput::Move(right_click))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(right_click, PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Up(right_click, PointerButton::Primary))?;
    submit(&mut ui, view, 200.0, 160.0)?;
    assert_eq!(*ui.context().read(clicks)?, 1);

    // Content overflows (480px inside 160px): thumb renders and clicking track pages down instead of clicking content.
    ui.context().set(content_height, px(480.0))?;
    let draws = submit(&mut ui, view, 200.0, 160.0)?;
    let thumb = draws
        .iter()
        .find_map(|d| is_thumb_draw(d, thumb_color))
        .expect("resting thumb draw when overflowing");
    assert!(thumb.1.width == px(4.0));
    assert!(thumb.1.height > px(20.0));

    let page_down = mouse_sample(1, 193.0, 130.0);
    ui.dispatch_pointer(view, PointerInput::Move(page_down))?;
    ui.dispatch_pointer(view, PointerInput::Down(page_down, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(page_down, PointerButton::Primary))?;
    submit(&mut ui, view, 200.0, 160.0)?;
    assert!(handle.metrics().unwrap().offset.y > px(0.0));
    assert_eq!(*ui.context().read(clicks)?, 1);

    // Drag thumb upward to scroll back toward top.
    let grab_y = thumb.0.y.get() + 40.0;
    let grab = mouse_sample(1, 193.0, grab_y);
    ui.dispatch_pointer(view, PointerInput::Down(grab, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(1, 193.0, 10.0)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(1, 193.0, 10.0), PointerButton::Primary),
    )?;
    submit(&mut ui, view, 200.0, 160.0)?;
    assert!(handle.metrics().unwrap().offset.y < px(80.0));

    Ok(())
}

#[test]
fn scroll_area_hover_visibility_and_hidden_mode() -> Result<()> {
    let mut ui = Ui::new();
    let hover_handle = ScrollHandle::new();
    let hidden_handle = ScrollHandle::new();
    let thumb_color = rgb(0xdd5522);

    let h1 = hover_handle.clone();
    let h2 = hidden_handle.clone();
    let view = ui.mount(component(move |_| {
        div()
            .w(px(300.0))
            .h(px(200.0))
            .flex()
            .flex_row()
            .gap(px(12.0))
            .child(
                ScrollArea::new(div().w_full().h(px(500.0)))
                    .scroll_handle(&h1)
                    .visibility(ScrollbarVisibility::Hover)
                    .flex_1()
                    .h_full()
                    .style_with(move |s| s.thumb_bg_rest = thumb_color),
            )
            .child(
                ScrollArea::new(div().w_full().h(px(500.0)))
                    .scroll_handle(&h2)
                    .visibility(ScrollbarVisibility::Hidden)
                    .flex_1()
                    .h_full()
                    .style_with(move |s| s.thumb_bg_rest = thumb_color),
            )
    }))?;

    // Hover mode starts hidden at rest.
    let draws = submit(&mut ui, view, 300.0, 200.0)?;
    assert!(
        !draws
            .iter()
            .any(|d| is_thumb_draw(d, thumb_color).is_some())
    );

    // Entering the left ScrollArea reveals its resting thumb via `reveal_when`.
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(1, 40.0, 60.0)))?;
    let draws = submit(&mut ui, view, 300.0, 200.0)?;
    assert!(
        draws
            .iter()
            .any(|d| is_thumb_draw(d, thumb_color).is_some())
    );

    // Moving outside hides it again.
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(1, 220.0, 60.0)))?;
    let draws = submit(&mut ui, view, 300.0, 200.0)?;
    assert!(
        !draws
            .iter()
            .any(|d| is_thumb_draw(d, thumb_color).is_some())
    );

    // Hidden mode never paints a thumb even when hovered and scrolled via wheel.
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_sample(1, 220.0, 60.0),
            ScrollDelta {
                x: px(0.0),
                y: px(60.0),
            },
        ),
    )?;
    let draws = submit(&mut ui, view, 300.0, 200.0)?;
    assert!(
        !draws
            .iter()
            .any(|d| is_thumb_draw(d, thumb_color).is_some())
    );
    assert_eq!(hidden_handle.metrics().unwrap().offset.y, px(60.0));

    Ok(())
}

#[test]
fn scroll_area_both_axes_and_gutter_mode_geometry() -> Result<()> {
    let mut ui = Ui::new();
    let both_handle = ScrollHandle::new();
    let gutter_handle = ScrollHandle::new();
    let thumb_color = rgb(0x2a7f62);

    let bh = both_handle.clone();
    let gh = gutter_handle.clone();
    let view = ui.mount(component(move |_| {
        div()
            .w(px(360.0))
            .h(px(220.0))
            .flex()
            .flex_row()
            .gap(px(16.0))
            .child(
                ScrollArea::new(div().min_w(px(400.0)).min_h(px(400.0)))
                    .axis(ScrollAreaAxis::Both)
                    .mode(ScrollbarMode::Overlay)
                    .scroll_handle(&bh)
                    .w_full()
                    .h_full()
                    .flex_1()
                    .style_with(move |s| s.thumb_bg_rest = thumb_color),
            )
            .child(
                ScrollArea::new(div().min_w(px(400.0)).min_h(px(400.0)))
                    .axis(ScrollAreaAxis::Both)
                    .mode(ScrollbarMode::Gutter)
                    .scroll_handle(&gh)
                    .w_full()
                    .h_full()
                    .flex_1()
                    .style_with(move |s| s.thumb_bg_rest = thumb_color),
            )
    }))?;

    let draws = submit(&mut ui, view, 360.0, 220.0)?;
    let thumbs: Vec<_> = draws
        .iter()
        .filter_map(|d| is_thumb_draw(d, thumb_color))
        .collect();
    // Both left (Overlay) and right (Gutter) 2D areas paint vertical + horizontal thumbs -> 4 thumbs.
    assert_eq!(thumbs.len(), 4);

    // Verify gutter mode reserves 10px track breadth from the viewport compared to overlay mode.
    let overlay_vp = both_handle.metrics().unwrap().viewport;
    let gutter_vp = gutter_handle.metrics().unwrap().viewport;
    assert_eq!(overlay_vp.width, px(172.0));
    assert_eq!(gutter_vp.width, px(162.0));
    assert_eq!(overlay_vp.height, px(220.0));
    assert_eq!(gutter_vp.height, px(210.0));

    // Wheel scrolls both axes on the overlay 2D area.
    ui.dispatch_pointer(
        view,
        PointerInput::Scroll(
            mouse_sample(1, 60.0, 60.0),
            ScrollDelta {
                x: px(32.0),
                y: px(45.0),
            },
        ),
    )?;
    submit(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(
        both_handle.metrics().unwrap().offset,
        Origin {
            x: px(32.0),
            y: px(45.0),
        }
    );

    Ok(())
}

#[test]
fn themed_scrollbar_for_virtual_list_scrolls_uniform_list() -> Result<()> {
    let mut ui = Ui::new();
    let list_handle = ListScrollHandle::new();
    let tracked = list_handle.clone();
    let thumb_color = rgb(0x7c3aed);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(220.0))
            .h(px(140.0))
            .relative()
            .flex()
            .flex_col()
            .items_stretch()
            .child(
                uniform_list(100usize, px(20.0), move |i| {
                    div().h(px(20.0)).child(text(format!("Row {i}")))
                })
                .scroll_handle(&tracked)
                .flex_1()
                .min_h(px(0.0)),
            )
            .child(
                ThemedScrollbar::for_list(&tracked)
                    .variant("thin")
                    .overlay_vertical(px(4.0), px(4.0), px(2.0))
                    .style_with(move |s| s.thumb_bg_rest = thumb_color),
            )
    }))?;

    let draws = submit(&mut ui, view, 220.0, 140.0)?;
    assert!(
        draws
            .iter()
            .any(|d| is_thumb_draw(d, thumb_color).is_some())
    );

    // Page down on the overlay virtual-list scrollbar track.
    let click_track = mouse_sample(1, 214.0, 120.0);
    ui.dispatch_pointer(view, PointerInput::Move(click_track))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Down(click_track, PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Up(click_track, PointerButton::Primary))?;
    submit(&mut ui, view, 220.0, 140.0)?;
    assert!(list_handle.position().unwrap().offset_px > 0.0);

    Ok(())
}

#[test]
fn scrollable_overlay_widgets_render_scrollbar_thumbs_when_overflowing() -> Result<()> {
    // 1. Select: fitting list has no thumb; overflowing list renders thin vertical thumb.
    {
        let mut ui = Ui::new();
        let short_val = ui.context().signal(None::<SharedString>);
        let long_val = ui.context().signal(None::<SharedString>);
        let short_open = ui.context().signal(true);
        let long_open = ui.context().signal(false);

        let short_opts = vec![
            SelectOption::new("a", "Alpha"),
            SelectOption::new("b", "Beta"),
        ];
        let long_opts: Vec<SelectOption> = (1..=16)
            .map(|i| SelectOption::new(format!("o-{i}"), format!("Option {i}")))
            .collect();

        let view = ui.mount(component(move |_| {
            div()
                .w(px(640.0))
                .h(px(480.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    Select::new(short_val, short_opts.clone())
                        .open(short_open)
                        .max_popup_height(px(180.0)),
                )
                .child(
                    Select::new(long_val, long_opts.clone())
                        .open(long_open)
                        .max_popup_height(px(160.0)),
                )
        }))?;

        let short_draws = submit(&mut ui, view, 640.0, 480.0)?;
        assert!(!has_thin_vertical_thumb(&short_draws));

        ui.context().set(short_open, false)?;
        ui.context().set(long_open, true)?;
        let long_draws = submit(&mut ui, view, 640.0, 480.0)?;
        assert!(has_thin_vertical_thumb(&long_draws));
    }

    // 2. DropdownMenu: overflowing menu renders thin vertical thumb.
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let items: Vec<MenuItem> = (1..=16)
            .map(|i| MenuItem::action(format!("Menu Entry {i}"), |_| Ok(())))
            .collect();

        let view = ui.mount(component(move |_| {
            div().w(px(640.0)).h(px(480.0)).child(
                DropdownMenu::new("Actions", items.clone())
                    .open(open)
                    .max_height(px(160.0)),
            )
        }))?;

        let draws = submit(&mut ui, view, 640.0, 480.0)?;
        assert!(has_thin_vertical_thumb(&draws));
    }

    // 3. Dialog: constrained max_height dialog renders thin vertical thumb when body overflows.
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let view = ui.mount(component(move |_| {
            div().w(px(640.0)).h(px(480.0)).child(
                Dialog::new(open)
                    .max_height(px(200.0))
                    .title("Terms")
                    .body(move || {
                        let mut col = div().flex().flex_col().gap(px(8.0));
                        for i in 1..=14 {
                            col = col.child(text(format!("Line {i}: Dialog scrollable clause")));
                        }
                        col
                    })
                    .footer(|| Button::new("Close")),
            )
        }))?;

        let draws = submit(&mut ui, view, 640.0, 480.0)?;
        assert!(has_thin_vertical_thumb(&draws));

        // Verify semantic node role is still Dialog and present.
        let tree = ui.semantic_tree(view)?;
        assert!(tree.nodes.values().any(|n| n.role == Role::Dialog));
    }

    // 4. Popover: constrained max_height popover renders thin vertical thumb when content overflows.
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let view = ui.mount(component(move |_| {
            div().w(px(640.0)).h(px(480.0)).child(
                Popover::new("Inspect", move |_| {
                    let mut col = div().flex().flex_col().gap(px(6.0));
                    for i in 1..=14 {
                        col = col.child(text(format!("Field {i}: Popover row")));
                    }
                    col
                })
                .open(open)
                .max_height(px(160.0)),
            )
        }))?;

        let draws = submit(&mut ui, view, 640.0, 480.0)?;
        assert!(has_thin_vertical_thumb(&draws));
    }

    Ok(())
}

#[test]
fn scroll_area_forwards_touch_fling_overrides() -> Result<()> {
    let touch = |id, x, y| PointerSample {
        id: PointerId(id),
        kind: PointerKind::Touch,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    };
    let viewport = Size {
        width: px(160.0),
        height: px(160.0),
    };

    let run_area = |friction: Option<f32>, disabled: bool| -> Result<(bool, f32)> {
        let mut ui = Ui::new();
        let handle = ScrollHandle::new();
        let view = ui.mount(component({
            let handle = handle.clone();
            move |_| {
                let area = ScrollArea::new(div().w_full().h(px(4000.0)).flex_shrink(0.0))
                    .scroll_handle(&handle)
                    .visibility(ScrollbarVisibility::Hidden)
                    .w(px(160.0))
                    .h(px(160.0));
                if disabled {
                    area.touch_fling(solor::TouchFlingConfig::disabled())
                } else if let Some(k) = friction {
                    area.touch_fling_friction(k)
                } else {
                    area
                }
            }
        }))?;
        submit(&mut ui, view, 160.0, 160.0)?;

        ui.dispatch_pointer(
            view,
            PointerInput::Down(touch(1, 80.0, 140.0), PointerButton::Primary),
        )?;
        std::thread::sleep(std::time::Duration::from_millis(20));
        ui.dispatch_pointer(view, PointerInput::Move(touch(1, 80.0, 110.0)))?;
        std::thread::sleep(std::time::Duration::from_millis(20));
        ui.dispatch_pointer(view, PointerInput::Move(touch(1, 80.0, 60.0)))?;
        ui.dispatch_pointer(
            view,
            PointerInput::Up(touch(1, 80.0, 60.0), PointerButton::Primary),
        )?;

        ui.flush()?;
        ui.layout(view, viewport)?;
        let release = ui.record_frame(view)?;
        let started = release.requests_animation_frame();
        ui.accept_pointer_frame(release.into_pointer_frame())?;
        if started {
            for step in 1..=250 {
                ui.dispatch_frame(view, std::time::Duration::from_millis(step * 16))?;
                ui.flush()?;
                ui.layout(view, viewport)?;
                let frame = ui.record_frame(view)?;
                let active = frame.requests_animation_frame();
                ui.accept_pointer_frame(frame.into_pointer_frame())?;
                if !active {
                    break;
                }
            }
        }
        Ok((started, handle.metrics().expect("metrics").offset.y.get()))
    };

    let (started_low, y_low) = run_area(Some(1.2), false)?;
    let (started_high, y_high) = run_area(Some(9.0), false)?;
    let (started_disabled, y_disabled) = run_area(None, true)?;
    assert!(started_low && started_high && !started_disabled);
    assert!(
        y_low > y_high + 150.0,
        "ScrollArea should forward touch_fling_friction (low={y_low}, high={y_high})"
    );
    assert!((y_disabled - 80.0).abs() <= 1.0);
    Ok(())
}
