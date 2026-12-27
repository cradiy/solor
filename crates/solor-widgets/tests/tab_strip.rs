//! Integration tests for [`TabStrip`] layout, customization, drag reorder, detach/hover hooks, and [`TitleBar`] composition.
use std::{cell::RefCell, rc::Rc, task::Waker, time::Duration};

use anyhow::Result;
use solor::{
    Draw, IntoElement, SharedString, Styled, Ui, ViewId, WindowControl, component, div,
    keyboard::{Key, KeyEvent, KeyState},
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px, rgb,
    semantics::Role,
    text,
};
use solor_widgets::{
    ControlSize, TabDetachOutcome, TabDetachRequest, TabExternalHover, TabItem, TabStrip,
    TabStripClosePolicy, TabStripHandle, TabStripSpec, TitleBar, TitleBarPlatform,
    TitleBarWindowControls, UnstyledTheme, WidgetTheme,
};

fn mouse_sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn accept_draws(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<Vec<Draw>> {
    for _ in 0..4 {
        ui.poll_tasks(Waker::noop())?;
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(width),
                height: px(height),
            },
        )?;
        if !ui.has_pending_bindings() {
            break;
        }
    }
    let (draws, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(draws)
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    let _ = accept_draws(ui, view, width, height)?;
    Ok(())
}

fn collect_border_sizes(draws: &[Draw], out: &mut Vec<Size>) {
    for draw in draws {
        match draw {
            Draw::Border { size, .. } => out.push(*size),
            Draw::Group { draws, .. } => collect_border_sizes(draws, out),
            _ => {}
        }
    }
}

fn click_at(
    ui: &mut Ui,
    view: ViewId,
    x: f32,
    y: f32,
    button: PointerButton,
) -> Result<Option<WindowControl>> {
    let p = mouse_sample(x, y);
    ui.dispatch_pointer(view, PointerInput::Move(p))?;
    let down = ui.dispatch_pointer(view, PointerInput::Down(p, button))?;
    let up = ui.dispatch_pointer(view, PointerInput::Up(p, button))?;
    Ok(down.or(up))
}

fn center_of(rect: SurfaceRect) -> (f32, f32) {
    (
        (rect.origin.x + rect.size.width * 0.5).get(),
        (rect.origin.y + rect.size.height * 0.5).get(),
    )
}

fn semantic_bounds_by_label(ui: &mut Ui, view: ViewId, label: &str) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds))
}

fn tab_bounds(ui: &mut Ui, view: ViewId, title: &str) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.role == Role::Tab && n.label.as_deref() == Some(title))
        .and_then(|n| n.bounds))
}

fn button_bounds(ui: &mut Ui, view: ViewId, label: &str) -> Result<Option<SurfaceRect>> {
    let tree = ui.semantic_tree(view)?;
    Ok(tree
        .nodes
        .values()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(label))
        .and_then(|n| n.bounds))
}

fn key_press(ui: &mut Ui, view: ViewId, key: Key) -> Result<()> {
    ui.dispatch_key(view, &KeyEvent::new(key.clone(), KeyState::Down))?;
    ui.dispatch_key(view, &KeyEvent::new(key, KeyState::Up))?;
    Ok(())
}

#[test]
fn tab_strip_appearance_styles_and_custom_hooks_resolve() -> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui.context().signal(vec![TabItem::new("a", "Alpha")]);

    for variant in ["chrome", "default", "pill", "compact"] {
        for size in [ControlSize::Sm, ControlSize::Md, ControlSize::Lg] {
            let style = UnstyledTheme.tab_strip_style(TabStripSpec {
                variant: Some(variant),
                size,
            });
            assert!(style.height.get() > 0.0);
            assert!(style.tab_height.get() > 0.0);
            assert_eq!(style.preview_width, px(256.0));

            let _strip = TabStrip::new(tabs)
                .variant(variant)
                .size(size)
                .h(px(42.0))
                .style_with(|s| {
                    s.tab_height = px(34.0);
                    s.preview_width = px(280.0);
                })
                .decorate(|d, _| Ok(d.into_element()));
        }
    }

    Ok(())
}

#[test]
fn tab_strip_select_add_close_middle_click_and_keyboard_navigation() -> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui.context().signal(vec![
        TabItem::new("t1", "Alpha"),
        TabItem::new("t2", "Beta"),
        TabItem::new("t3", "Disabled").disabled(true),
        TabItem::new("t4", "Gamma"),
    ]);
    let selected = ui.context().signal(Some(SharedString::from("t1")));
    let closed: Rc<RefCell<Vec<SharedString>>> = Rc::new(RefCell::new(Vec::new()));
    let added = ui.context().signal(0_u32);
    let closed_cb = closed.clone();

    let view = ui.mount(component(move |_| {
        let closed_inner = closed_cb.clone();
        TabStrip::new(tabs)
            .active(selected)
            .close_policy(TabStripClosePolicy::Always)
            .on_select(move |id, cx| cx.set(selected, Some(id.clone())))
            .on_close(move |id, cx| {
                closed_inner.borrow_mut().push(id.clone());
                cx.update_in_place(tabs, |list| list.retain(|t| t.id != *id))
            })
            .on_add(move |cx| {
                let n = *cx.read(added)? + 1;
                cx.set(added, n)
            })
    }))?;

    accept(&mut ui, view, 800.0, 100.0)?;

    // Click Beta tab to select it and focus it.
    let beta_rect = tab_bounds(&mut ui, view, "Beta")?.expect("Beta tab bounds");
    let (bx, by) = center_of(beta_rect);
    click_at(&mut ui, view, bx, by, PointerButton::Primary)?;
    accept(&mut ui, view, 800.0, 100.0)?;
    assert_eq!(*ui.context().read(selected)?, Some("t2".into()));

    // Keyboard Right skips Disabled (`t3`) and selects `t4` ("Gamma"); Left returns to `t2`.
    key_press(&mut ui, view, Key::ArrowRight)?;
    accept(&mut ui, view, 800.0, 100.0)?;
    assert_eq!(*ui.context().read(selected)?, Some("t4".into()));

    key_press(&mut ui, view, Key::Home)?;
    accept(&mut ui, view, 800.0, 100.0)?;
    assert_eq!(*ui.context().read(selected)?, Some("t1".into()));

    // Click trailing `+` button fires `on_add`.
    let add_rect = button_bounds(&mut ui, view, "New tab")?.expect("New tab button");
    let (ax, ay) = center_of(add_rect);
    click_at(&mut ui, view, ax, ay, PointerButton::Primary)?;
    accept(&mut ui, view, 800.0, 100.0)?;
    assert_eq!(*ui.context().read(added)?, 1);

    // Click close button inside the first tab (`Alpha`) closes it without selecting Beta.
    let alpha_rect = tab_bounds(&mut ui, view, "Alpha")?.expect("Alpha bounds");
    let tree = ui.semantic_tree(view)?;
    let close_rect = tree
        .nodes
        .values()
        .filter(|n| n.role == Role::Button && n.label.as_deref() == Some("Close tab"))
        .filter_map(|n| n.bounds)
        .find(|r| {
            r.origin.x >= alpha_rect.origin.x
                && r.origin.x + r.size.width <= alpha_rect.origin.x + alpha_rect.size.width
        })
        .expect("Alpha close button");
    let (cx_pos, cy_pos) = center_of(close_rect);
    click_at(&mut ui, view, cx_pos, cy_pos, PointerButton::Primary)?;
    accept(&mut ui, view, 800.0, 100.0)?;
    assert_eq!(&*closed.borrow(), &[SharedString::from("t1")]);

    // Middle-click Gamma closes it as well.
    let gamma_rect = tab_bounds(&mut ui, view, "Gamma")?.expect("Gamma bounds");
    let (gx, gy) = center_of(gamma_rect);
    click_at(&mut ui, view, gx, gy, PointerButton::Middle)?;
    accept(&mut ui, view, 800.0, 100.0)?;
    assert_eq!(
        &*closed.borrow(),
        &[SharedString::from("t1"), SharedString::from("t4")]
    );

    Ok(())
}

#[test]
fn tab_strip_drag_reorders_within_partition_and_respects_pinned_boundary() -> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui.context().signal(vec![
        TabItem::new("p1", "Pin 1").pinned(true),
        TabItem::new("p2", "Pin 2").pinned(true),
        TabItem::new("r1", "Doc 1"),
        TabItem::new("r2", "Doc 2"),
    ]);

    let view = ui.mount(component(move |_| {
        TabStrip::new(tabs)
            .pinned_tab_width(px(44.0))
            .max_tab_width(px(160.0))
            .spring_animations(false)
    }))?;
    accept(&mut ui, view, 600.0, 80.0)?;

    // Verify pinned tabs are compact (`44px`) and precede regular tabs (`160px`).
    let p1 = tab_bounds(&mut ui, view, "Pin 1")?.expect("p1");
    let p2 = tab_bounds(&mut ui, view, "Pin 2")?.expect("p2");
    let r1 = tab_bounds(&mut ui, view, "Doc 1")?.expect("r1");
    let r2 = tab_bounds(&mut ui, view, "Doc 2")?.expect("r2");
    assert_eq!(p1.size.width, px(44.0));
    assert_eq!(r1.size.width, px(160.0));
    assert!(p2.origin.x > p1.origin.x && r1.origin.x > p2.origin.x && r2.origin.x > r1.origin.x);

    // Drag `Doc 1` right past `Doc 2`'s center -> reorders `[p1, p2, r2, r1]`.
    let (r1x, r1y) = center_of(r1);
    let r2x = (r2.origin.x + r2.size.width * 0.75).get();
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(r1x, r1y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(r2x, r1y)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(r2x, r1y), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 600.0, 80.0)?;

    let order_after_right: Vec<String> = ui
        .context()
        .read(tabs)?
        .iter()
        .map(|t| t.id.as_ref().to_owned())
        .collect();
    assert_eq!(order_after_right, vec!["p1", "p2", "r2", "r1"]);

    // Try dragging `r2` far left over the pinned tabs -> stays clamped at index 2 (pinned boundary).
    let r2_now = tab_bounds(&mut ui, view, "Doc 2")?.expect("r2 now");
    let (r2x_now, r2y_now) = center_of(r2_now);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(r2x_now, r2y_now), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(12.0, r2y_now)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(12.0, r2y_now), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 600.0, 80.0)?;

    let order_after_pinned_clamp: Vec<String> = ui
        .context()
        .read(tabs)?
        .iter()
        .map(|t| t.id.as_ref().to_owned())
        .collect();
    assert_eq!(order_after_pinned_clamp, vec!["p1", "p2", "r2", "r1"]);

    // Drag pinned `p1` right past `p2` -> reorders within pinned partition `[p2, p1, r2, r1]`.
    let p1_now = tab_bounds(&mut ui, view, "Pin 1")?.expect("p1");
    let p2_now = tab_bounds(&mut ui, view, "Pin 2")?.expect("p2");
    let (p1x, p1y) = center_of(p1_now);
    let p2x = (p2_now.origin.x + p2_now.size.width * 0.85).get();
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(p1x, p1y), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(p2x, p1y)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(p2x, p1y), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 600.0, 80.0)?;

    let order_after_pin_swap: Vec<String> = ui
        .context()
        .read(tabs)?
        .iter()
        .map(|t| t.id.as_ref().to_owned())
        .collect();
    assert_eq!(order_after_pin_swap, vec!["p2", "p1", "r2", "r1"]);

    Ok(())
}

#[test]
fn tab_strip_detach_hook_and_external_hover_gap_preview() -> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui
        .context()
        .signal(vec![TabItem::new("a", "One"), TabItem::new("b", "Two")]);
    let handle = TabStripHandle::new();
    let detach_requests: Rc<RefCell<Vec<TabDetachRequest>>> = Rc::new(RefCell::new(Vec::new()));
    let detach_cb = detach_requests.clone();
    let strip_handle = handle.clone();

    let view = ui.mount(component(move |_| {
        let detach_inner = detach_cb.clone();
        div().w_full().h_full().flex().flex_col().child(
            TabStrip::new(tabs)
                .handle(&strip_handle)
                .max_tab_width(px(140.0))
                .detach_threshold(px(24.0))
                .spring_animations(false)
                .on_detach_drag(move |req, _| {
                    detach_inner.borrow_mut().push(req);
                    Ok(TabDetachOutcome::Taken)
                }),
        )
    }))?;
    accept(&mut ui, view, 600.0, 120.0)?;

    let bounds = handle.strip_bounds().expect("recorded strip bounds");
    assert!(bounds.size.width > px(500.0));
    assert!(handle.contains_view_point(
        Origin {
            x: px(100.0),
            y: px(15.0)
        },
        px(4.0)
    ));
    assert!(!handle.contains_view_point(
        Origin {
            x: px(100.0),
            y: px(90.0)
        },
        px(4.0)
    ));

    // External hover at index 0 pushes both existing tabs rightward and renders the drop indicator;
    // clearing restores both positions and removes the indicator.
    let one_before = tab_bounds(&mut ui, view, "One")?.expect("One before");
    let two_before = tab_bounds(&mut ui, view, "Two")?.expect("Two before");
    let draws_before = accept_draws(&mut ui, view, 600.0, 120.0)?;
    let mut borders_before = Vec::new();
    collect_border_sizes(&draws_before, &mut borders_before);
    assert!(borders_before.is_empty());

    handle.set_external_hover(Some(TabExternalHover {
        local_x: px(16.0),
        tab_width: Some(px(120.0)),
        pinned: false,
    }));
    let draws_hover = accept_draws(&mut ui, view, 600.0, 120.0)?;
    let mut borders_hover = Vec::new();
    collect_border_sizes(&draws_hover, &mut borders_hover);
    assert_eq!(borders_hover.len(), 1);
    assert_eq!(borders_hover[0].width, px(120.0));

    let one_shifted = tab_bounds(&mut ui, view, "One")?.expect("One shifted");
    assert!(one_shifted.origin.x >= one_before.origin.x + px(115.0));
    assert_eq!(
        handle.insertion_index_for_view_x(bounds.origin.x + px(16.0), false),
        Some(0)
    );

    handle.set_external_hover(None);
    let draws_after = accept_draws(&mut ui, view, 600.0, 120.0)?;
    let mut borders_after = Vec::new();
    collect_border_sizes(&draws_after, &mut borders_after);
    assert!(borders_after.is_empty());
    let one_restored = tab_bounds(&mut ui, view, "One")?.expect("One restored");
    assert_eq!(one_restored.origin.x, one_before.origin.x);
    let _ = two_before;

    // Pulling tab "One" down past `detach_threshold` (y = 85 > bottom + 24) fires `on_detach_drag`.
    let (ox, oy) = center_of(one_restored);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(ox, oy), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(ox, oy + 10.0)))?;
    assert!(detach_requests.borrow().is_empty());
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(ox, oy + 80.0)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(ox, oy + 80.0), PointerButton::Primary),
    )?;

    let reqs = detach_requests.borrow();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].item.id, "a");
    assert_eq!(reqs[0].index, 0);
    assert!(!reqs[0].is_last_tab);

    Ok(())
}

#[test]
fn tab_strip_composes_inside_title_bar_with_empty_space_drag_and_custom_renderers() -> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui.context().signal(vec![
        TabItem::new("home", "Home").accent(rgb(0x8b5cf6)),
        TabItem::new("docs", "Docs").accent(rgb(0x06b6d4)),
    ]);
    let selected = ui.context().signal(Some(SharedString::from("home")));
    let custom_rendered = Rc::new(RefCell::new(0_usize));
    let custom_counter = custom_rendered.clone();

    let view = ui.mount(component(move |_| {
        let custom_inner = custom_counter.clone();
        TitleBar::new()
            .platform(TitleBarPlatform::Linux)
            .window_controls(TitleBarWindowControls::Always)
            .center(
                TabStrip::new(tabs)
                    .active(selected)
                    .max_tab_width(px(140.0))
                    .on_select(move |id, cx| cx.set(selected, Some(id.clone())))
                    .render_tab(move |item, _, _| {
                        *custom_inner.borrow_mut() += 1;
                        div()
                            .w_full()
                            .h_full()
                            .px(px(12.0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(text(item.title.clone()))
                    }),
            )
    }))?;

    accept(&mut ui, view, 800.0, 120.0)?;
    assert_eq!(*custom_rendered.borrow(), 2);

    // Clicking the custom-rendered "Docs" tab selects it instead of initiating a window drag.
    let docs = tab_bounds(&mut ui, view, "Docs")?.expect("Docs bounds");
    let (dx, dy) = center_of(docs);
    assert_eq!(
        click_at(&mut ui, view, dx, dy, PointerButton::Primary)?,
        None
    );
    accept(&mut ui, view, 800.0, 120.0)?;
    assert_eq!(*ui.context().read(selected)?, Some("docs".into()));

    // Pressing the empty area to the right of all tabs (x = 580, y = 20) drags the window.
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Down(mouse_sample(580.0, 20.0), PointerButton::Primary)
        )?,
        Some(WindowControl::Drag)
    );
    assert_eq!(
        ui.dispatch_pointer(
            view,
            PointerInput::Up(mouse_sample(580.0, 20.0), PointerButton::Primary)
        )?,
        None
    );

    // Stepping a spring frame when enabled should also run cleanly without panics.
    ui.dispatch_frame(view, Duration::from_millis(16))?;

    Ok(())
}

#[test]
fn tab_strip_hover_preview_shows_only_for_inactive_tabs_and_dismisses_on_press() -> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui.context().signal(vec![
        TabItem::new("a", "Alpha").subtitle("alpha.solor.dev"),
        TabItem::new("b", "Beta").subtitle("beta.solor.dev"),
        TabItem::new("c", "Gamma").subtitle("gamma.solor.dev"),
    ]);
    let selected = ui.context().signal(Some(SharedString::from("a")));

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().flex().flex_col().child(
            TabStrip::new(tabs)
                .active(selected)
                .max_tab_width(px(140.0))
                .spring_animations(false)
                .hover_preview_delay(Duration::ZERO)
                .on_select(move |id, cx| cx.set(selected, Some(id.clone())))
                .render_preview(move |item, _| {
                    div()
                        .w_full()
                        .p(px(10.0))
                        .label(format!("Preview: {}", item.title))
                        .child(text(item.subtitle.clone().unwrap_or_default()))
                }),
        )
    }))?;
    accept(&mut ui, view, 640.0, 260.0)?;

    let alpha = tab_bounds(&mut ui, view, "Alpha")?.expect("Alpha");
    let beta = tab_bounds(&mut ui, view, "Beta")?.expect("Beta");
    let gamma = tab_bounds(&mut ui, view, "Gamma")?.expect("Gamma");

    // Hovering the active tab ("Alpha") never opens a hover preview card.
    let (ax, ay) = center_of(alpha);
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(ax, ay)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert_eq!(
        semantic_bounds_by_label(&mut ui, view, "Preview: Alpha")?,
        None
    );
    assert_eq!(
        semantic_bounds_by_label(&mut ui, view, "Preview: Beta")?,
        None
    );

    // Moving to inactive tab "Beta" opens its preview card anchored below the strip.
    let (bx, by) = center_of(beta);
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(bx, by)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    let beta_preview = semantic_bounds_by_label(&mut ui, view, "Preview: Beta")?
        .expect("Beta hover preview bounds");
    assert!(beta_preview.origin.y >= beta.origin.y + beta.size.height);

    // Moving to another inactive tab ("Gamma") updates the preview card target cleanly.
    let (gx, gy) = center_of(gamma);
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(gx, gy)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert_eq!(
        semantic_bounds_by_label(&mut ui, view, "Preview: Beta")?,
        None
    );
    assert!(semantic_bounds_by_label(&mut ui, view, "Preview: Gamma")?.is_some());

    // Moving back onto active tab "Alpha" hides the preview card.
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(ax, ay)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert_eq!(
        semantic_bounds_by_label(&mut ui, view, "Preview: Alpha")?,
        None
    );
    assert_eq!(
        semantic_bounds_by_label(&mut ui, view, "Preview: Gamma")?,
        None
    );

    // Hovering "Beta" again opens preview, and pressing it dismisses preview + selects "Beta".
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(bx, by)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert!(semantic_bounds_by_label(&mut ui, view, "Preview: Beta")?.is_some());

    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(bx, by), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(bx, by), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert_eq!(*ui.context().read(selected)?, Some("b".into()));
    assert_eq!(
        semantic_bounds_by_label(&mut ui, view, "Preview: Beta")?,
        None
    );

    Ok(())
}

#[test]
fn tab_strip_hover_preview_respects_delay_and_default_card_rendering() -> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui.context().signal(vec![
        TabItem::new("a", "Alpha").subtitle("alpha.solor.dev"),
        TabItem::new("b", "Beta")
            .subtitle("beta.solor.dev")
            .accent(rgb(0x3b82f6)),
    ]);
    let selected = ui.context().signal(Some(SharedString::from("a")));

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().flex().flex_col().child(
            TabStrip::new(tabs)
                .active(selected)
                .max_tab_width(px(140.0))
                .spring_animations(false)
                .hover_preview(true)
                .hover_preview_delay(Duration::from_millis(30))
                .on_select(move |id, cx| cx.set(selected, Some(id.clone()))),
        )
    }))?;
    let baseline_draws = accept_draws(&mut ui, view, 600.0, 220.0)?;
    let mut baseline_borders = Vec::new();
    collect_border_sizes(&baseline_draws, &mut baseline_borders);
    assert!(baseline_borders.is_empty());

    // Hovering inactive "Beta" does not open the default card before the dwell delay elapses.
    let beta = tab_bounds(&mut ui, view, "Beta")?.expect("Beta");
    let (bx, by) = center_of(beta);
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(bx, by)))?;
    let immediate_draws = accept_draws(&mut ui, view, 600.0, 220.0)?;
    let mut immediate_borders = Vec::new();
    collect_border_sizes(&immediate_draws, &mut immediate_borders);
    assert!(immediate_borders.is_empty());

    // Once the dwell timer fires, the default PreviewCard renders below the strip with its border.
    std::thread::sleep(Duration::from_millis(50));
    let opened_draws = accept_draws(&mut ui, view, 600.0, 220.0)?;
    let mut opened_borders = Vec::new();
    collect_border_sizes(&opened_draws, &mut opened_borders);
    assert_eq!(opened_borders.len(), 1);
    assert_eq!(opened_borders[0].width, px(256.0));

    // Clicking "Beta" selects it and dismisses the default card.
    click_at(&mut ui, view, bx, by, PointerButton::Primary)?;
    let after_click_draws = accept_draws(&mut ui, view, 600.0, 220.0)?;
    let mut after_click_borders = Vec::new();
    collect_border_sizes(&after_click_draws, &mut after_click_borders);
    assert_eq!(*ui.context().read(selected)?, Some("b".into()));
    assert!(after_click_borders.is_empty());

    Ok(())
}

#[test]
fn tab_strip_chrome_wings_and_compact_min_width_are_explicit() -> Result<()> {
    // Setting style.chrome_wings = false disables concave bottom wings even without "pill"/"compact" variant,
    // and min_tab_width = 16px is NOT clamped up to 24px.
    let mut ui = Ui::new();
    let tabs = ui.context().signal(vec![
        TabItem::new("a", "A"),
        TabItem::new("b", "B"),
        TabItem::new("c", "C"),
        TabItem::new("d", "D"),
    ]);

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().child(
            TabStrip::new(tabs)
                .min_tab_width(px(16.0))
                .max_tab_width(px(16.0))
                .spring_animations(false)
                .style_with(|s| {
                    s.chrome_wings = false;
                }),
        )
    }))?;
    accept(&mut ui, view, 400.0, 120.0)?;
    let b = tab_bounds(&mut ui, view, "A")?.expect("tab A");
    assert!(
        (b.size.width.get() - 16.0).abs() < 0.5,
        "explicit 16px tab width must not be clamped to 24px, got {}",
        b.size.width.get()
    );

    Ok(())
}

#[test]
fn tab_strip_accepts_signal_vec_with_fine_grained_updates_and_drag_reorder() -> Result<()> {
    use std::collections::HashMap;

    let mut ui = Ui::new();
    let tabs = ui.context().signal_vec([
        TabItem::new("a", "Alpha"),
        TabItem::new("b", "Beta"),
        TabItem::new("c", "Gamma"),
    ]);
    let selected = ui.context().signal(Some(SharedString::from("a")));
    let mount_counts: Rc<RefCell<HashMap<String, usize>>> = Rc::default();
    let counts_ref = Rc::clone(&mount_counts);

    let view = ui.mount(component(move |_| {
        let counts_ref = Rc::clone(&counts_ref);
        div().w_full().h_full().child(
            TabStrip::new(tabs)
                .active(selected)
                .max_tab_width(px(140.0))
                .spring_animations(false)
                .on_select(move |id, cx| cx.set(selected, Some(id.clone())))
                .render_icon(move |item, _, _| {
                    *counts_ref
                        .borrow_mut()
                        .entry(item.id.to_string())
                        .or_default() += 1;
                    div().w(px(12.0)).h(px(12.0))
                }),
        )
    }))?;
    accept(&mut ui, view, 640.0, 120.0)?;
    assert_eq!(mount_counts.borrow().get("a"), Some(&1));
    assert_eq!(mount_counts.borrow().get("b"), Some(&1));
    assert_eq!(mount_counts.borrow().get("c"), Some(&1));

    // Editing a single tab in-place updates its title without remounting any tab.
    tabs.update_in_place(1, &mut ui.context(), |item| {
        item.title = SharedString::from("Beta Edited");
    })?;
    accept(&mut ui, view, 640.0, 120.0)?;
    assert!(tab_bounds(&mut ui, view, "Beta Edited")?.is_some());
    assert_eq!(mount_counts.borrow().get("a"), Some(&1));
    assert_eq!(mount_counts.borrow().get("b"), Some(&1));
    assert_eq!(mount_counts.borrow().get("c"), Some(&1));

    // Built-in drag reorder moves the item directly inside SignalVec without remounting.
    let alpha_before = tab_bounds(&mut ui, view, "Alpha")?.expect("Alpha bounds");
    let beta_before = tab_bounds(&mut ui, view, "Beta Edited")?.expect("Beta bounds");
    let (ax, ay) = center_of(alpha_before);
    let (bx, _) = center_of(beta_before);
    ui.dispatch_pointer(
        view,
        PointerInput::Down(mouse_sample(ax, ay), PointerButton::Primary),
    )?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(bx + 10.0, ay)))?;
    ui.dispatch_pointer(
        view,
        PointerInput::Up(mouse_sample(bx + 10.0, ay), PointerButton::Primary),
    )?;
    accept(&mut ui, view, 640.0, 120.0)?;

    let order: Vec<SharedString> = {
        let cx = ui.context();
        tabs.items(&cx)?
            .iter()
            .map(|&sig| cx.read(sig).map(|t| t.id.clone()))
            .collect::<Result<_>>()?
    };
    assert_eq!(order, ["b", "a", "c"]);
    assert_eq!(mount_counts.borrow().get("a"), Some(&1));
    assert_eq!(mount_counts.borrow().get("b"), Some(&1));
    assert_eq!(mount_counts.borrow().get("c"), Some(&1));

    // Pushing mounts only the new tab; removing unmounts only the removed tab.
    tabs.push(TabItem::new("d", "Delta"), &mut ui.context())?;
    accept(&mut ui, view, 640.0, 120.0)?;
    assert!(tab_bounds(&mut ui, view, "Delta")?.is_some());
    assert_eq!(mount_counts.borrow().get("d"), Some(&1));
    assert_eq!(mount_counts.borrow().get("a"), Some(&1));

    tabs.remove(0, &mut ui.context())?;
    accept(&mut ui, view, 640.0, 120.0)?;
    assert_eq!(tab_bounds(&mut ui, view, "Beta Edited")?, None);
    assert!(tab_bounds(&mut ui, view, "Alpha")?.is_some());

    Ok(())
}

#[test]
fn icon_source_supports_dynamic_svg_resource_name() -> Result<()> {
    use solor::{AssetSource, Draw, layout::Size};
    use solor_widgets::IconSource;
    use std::borrow::Cow;

    const A: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8"><path d="M0 0h8v8Z"/></svg>"#;
    const B: &[u8] =
        br#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><path d="M0 0h16v8Z"/></svg>"#;

    struct Pack;
    impl AssetSource for Pack {
        fn svg(&self, name: &str) -> Result<Option<Cow<'_, [u8]>>> {
            Ok(match name {
                "a" => Some(A.into()),
                "b" => Some(B.into()),
                _ => None,
            })
        }
    }

    let mut ui = Ui::new().with_assets(Pack);
    let icon_name = ui.context().signal("a");
    let tabs = ui.context().signal_vec([TabItem::new("t1", "Doc")]);
    let view = ui.mount(component(move |_| {
        div()
            .w_full()
            .h_full()
            .child(
                TabStrip::new(tabs)
                    .spring_animations(false)
                    .render_icon(move |_, _, cx| {
                        let color = cx.signal(rgb(0x111111));
                        let icon_cx = solor_widgets::IconContext {
                            size: solor::style::Property::from(solor::Length::from(px(16.0))),
                            color,
                        };
                        IconSource::svg(icon_name).render(&icon_cx, cx)
                    }),
            )
    }))?;

    let draws_a = accept_draws(&mut ui, view, 320.0, 80.0)?;
    let svg_a: Vec<Size> = draws_a
        .iter()
        .filter_map(|d| match d {
            Draw::Svg { size, .. } => Some(*size),
            _ => None,
        })
        .collect();
    assert!(!svg_a.is_empty());

    ui.context().set(icon_name, "b")?;
    let draws_b = accept_draws(&mut ui, view, 320.0, 80.0)?;
    let svg_b: Vec<Size> = draws_b
        .iter()
        .filter_map(|d| match d {
            Draw::Svg { size, .. } => Some(*size),
            _ => None,
        })
        .collect();
    assert!(!svg_b.is_empty());
    // "a" is 1:1 (square), "b" is 2:1 (wider than tall).
    assert!((svg_a[0].width.get() - svg_a[0].height.get()).abs() < 0.5);
    assert!(svg_b[0].width.get() > svg_b[0].height.get() * 1.5);
    Ok(())
}

#[test]
fn tab_strip_controlled_none_leaves_no_tab_selected_and_allows_first_tab_hover_preview()
-> Result<()> {
    let mut ui = Ui::new();
    let tabs = ui.context().signal_vec([
        TabItem::new("a", "Alpha").subtitle("alpha.solor.dev"),
        TabItem::new("b", "Beta").subtitle("beta.solor.dev"),
    ]);
    let selected: solor::Signal<Option<SharedString>> = ui.context().signal(None);

    let view = ui.mount(component(move |_| {
        div().w_full().h_full().flex().flex_col().child(
            TabStrip::new(tabs)
                .active(selected)
                .max_tab_width(px(140.0))
                .spring_animations(false)
                .hover_preview_delay(Duration::ZERO)
                .on_select(move |id, cx| cx.set(selected, Some(id.clone())))
                .render_preview(move |item, _| {
                    div()
                        .w_full()
                        .p(px(10.0))
                        .label(format!("Preview: {}", item.title))
                        .child(text(item.subtitle.clone().unwrap_or_default()))
                }),
        )
    }))?;
    accept(&mut ui, view, 640.0, 260.0)?;

    // With controlled active == None, neither tab (including the first tab) is marked selected.
    let tree = ui.semantic_tree(view)?;
    for title in ["Alpha", "Beta"] {
        let node = tree
            .nodes
            .values()
            .find(|n| n.role == Role::Tab && n.label.as_deref() == Some(title))
            .expect("tab node");
        assert_eq!(node.selected, Some(false), "{title} should not be selected");
    }

    // Hovering the first tab ("Alpha") opens its hover preview card.
    let alpha = tab_bounds(&mut ui, view, "Alpha")?.expect("Alpha");
    let (ax, ay) = center_of(alpha);
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(ax, ay)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert!(semantic_bounds_by_label(&mut ui, view, "Preview: Alpha")?.is_some());

    // Selecting "Alpha" marks it selected and hides its hover preview.
    ui.context().set(selected, Some(SharedString::from("a")))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert_eq!(
        semantic_bounds_by_label(&mut ui, view, "Preview: Alpha")?,
        None
    );
    let tree = ui.semantic_tree(view)?;
    let alpha_node = tree
        .nodes
        .values()
        .find(|n| n.role == Role::Tab && n.label.as_deref() == Some("Alpha"))
        .expect("Alpha node");
    assert_eq!(alpha_node.selected, Some(true));

    // Clearing selection back to None allows the first tab to show hover preview again.
    ui.context().set(selected, None)?;
    accept(&mut ui, view, 640.0, 260.0)?;
    let beta = tab_bounds(&mut ui, view, "Beta")?.expect("Beta");
    let (bx, by) = center_of(beta);
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(bx, by)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    ui.dispatch_pointer(view, PointerInput::Move(mouse_sample(ax, ay)))?;
    accept(&mut ui, view, 640.0, 260.0)?;
    assert!(semantic_bounds_by_label(&mut ui, view, "Preview: Alpha")?.is_some());
    Ok(())
}
