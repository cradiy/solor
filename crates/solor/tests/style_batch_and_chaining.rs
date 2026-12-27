//! Tests for `bind_style` batch subscriptions, coalesced multi-edge cascade rules,
//! chained node event listeners, and unmount subscription cleanup.
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    Draw, Fill, StyleRefinement, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::{SemanticAction, SemanticActionKind},
    style::Corners,
};

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<Vec<Draw>> {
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

fn mouse(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_down(key: Key) -> KeyEvent {
    KeyEvent::new(key, KeyState::Down)
}

#[derive(Clone, PartialEq)]
struct BoxVisual {
    bg: solor::Rgba,
    radius: solor::Pixels,
    width: solor::Pixels,
    pad: solor::Pixels,
}

#[test]
fn bind_style_updates_paint_and_layout_and_cleans_up_on_unmount() -> Result<()> {
    let mut ui = Ui::new();
    let visual = ui.context().signal(BoxVisual {
        bg: rgb(0x112233),
        radius: px(4.0),
        width: px(40.0),
        pad: px(6.0),
    });

    let view = ui.mount(component(move |_| {
        div().items_start().child(
            div()
                .h(px(30.0))
                .bind_style(visual, true, |v, style| {
                    style.bg(v.bg).rounded(v.radius).w(v.width).p(v.pad)
                })
                .child(div().size(px(10.0))),
        )
    }))?;

    let draws = accept(&mut ui, view, 200.0, 100.0)?;
    let root = ui.root(view)?;
    let box_node = ui.children(view, root)?.next().unwrap();
    let inner = ui.children(view, box_node)?.next().unwrap();
    assert_eq!(
        ui.geometry(view, box_node)
            .expect("box geometry")
            .metrics
            .size
            .width,
        px(40.0)
    );
    assert_eq!(
        ui.geometry(view, inner).expect("inner geometry").origin,
        Origin {
            x: px(6.0),
            y: px(6.0)
        }
    );
    assert!(draws.iter().any(|d| matches!(
        d,
        Draw::Fill { fill, corner_radii, .. }
            if *fill == Fill::from(rgb(0x112233)) && *corner_radii == Corners::all(px(4.0))
    )));

    ui.context().set(
        visual,
        BoxVisual {
            bg: rgb(0x445566),
            radius: px(12.0),
            width: px(80.0),
            pad: px(10.0),
        },
    )?;
    let draws = accept(&mut ui, view, 200.0, 100.0)?;
    assert_eq!(
        ui.geometry(view, box_node)
            .expect("box geometry")
            .metrics
            .size
            .width,
        px(80.0)
    );
    assert_eq!(
        ui.geometry(view, inner).expect("inner geometry").origin,
        Origin {
            x: px(10.0),
            y: px(10.0),
        }
    );
    assert!(draws.iter().any(|d| matches!(
        d,
        Draw::Fill { fill, corner_radii, .. }
            if *fill == Fill::from(rgb(0x445566)) && *corner_radii == Corners::all(px(12.0))
    )));

    ui.unmount(view)?;
    ui.context().set(
        visual,
        BoxVisual {
            bg: rgb(0x778899),
            radius: px(2.0),
            width: px(20.0),
            pad: px(2.0),
        },
    )?;
    assert!(!ui.has_pending_bindings());
    Ok(())
}

#[test]
fn coalesced_multi_edge_bindings_preserve_cascade_and_prune_full_fixed_overrides() -> Result<()> {
    let mut ui = Ui::new();
    let all_radius = ui.context().signal(px(10.0));
    let top_radius = ui.context().signal(px(6.0));
    let left_radius = ui.context().signal(px(14.0));
    let pruned_px = ui.context().signal(px(4.0));

    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .items_start()
            // 1. All corners bound, top-left overridden by fixed 0.
            .child(
                div()
                    .size(px(30.0))
                    .bg(rgb(0x111111))
                    .rounded(all_radius)
                    .rounded_tl(px(0.0)),
            )
            // 2. Top-left fixed 0, then overwritten by all-corners signal.
            .child(
                div()
                    .size(px(30.0))
                    .bg(rgb(0x222222))
                    .rounded_tl(px(0.0))
                    .rounded(all_radius),
            )
            // 3. Partial overlap: top corners bound to top_radius, left corners bound to left_radius.
            .child(
                div()
                    .size(px(30.0))
                    .bg(rgb(0x333333))
                    .rounded_t(top_radius)
                    .rounded_l(left_radius),
            )
            // 4. Horizontal padding bound to pruned_px, then BOTH left & right fixed -> pruned!
            .child(
                div()
                    .px(pruned_px)
                    .pl(px(5.0))
                    .pr(px(7.0))
                    .child(div().size(px(10.0))),
            )
            // 5. StyleRefinement::refine preserves partial fixed override on top of coalesced binding.
            .child(
                div()
                    .with_style(&StyleRefinement::default().p(all_radius))
                    .with_style(&StyleRefinement::default().pl(px(3.0)))
                    .child(div().size(px(10.0))),
            )
    }))?;

    let find_radii = |draws: &[Draw], color: solor::Rgba| -> Corners<solor::Pixels> {
        draws
            .iter()
            .find_map(|d| match d {
                Draw::Fill {
                    fill, corner_radii, ..
                } if *fill == Fill::from(color) => Some(*corner_radii),
                _ => None,
            })
            .expect("matching fill draw")
    };

    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    assert_eq!(
        find_radii(&draws, rgb(0x111111)),
        Corners {
            top_left: px(0.0),
            top_right: px(10.0),
            bottom_right: px(10.0),
            bottom_left: px(10.0),
        }
    );
    assert_eq!(find_radii(&draws, rgb(0x222222)), Corners::all(px(10.0)));
    assert_eq!(
        find_radii(&draws, rgb(0x333333)),
        Corners {
            top_left: px(14.0),
            top_right: px(6.0),
            bottom_right: px(0.0),
            bottom_left: px(14.0),
        }
    );

    // Updating pruned_px must NOT schedule any pending binding because both pl & pr were fixed.
    ui.context().set(pruned_px, px(20.0))?;
    assert!(!ui.has_pending_bindings());

    // Updating all_radius updates boxes 1, 2, and 5 while keeping fixed overrides intact.
    ui.context().set(all_radius, px(12.0))?;
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    assert_eq!(
        find_radii(&draws, rgb(0x111111)),
        Corners {
            top_left: px(0.0),
            top_right: px(12.0),
            bottom_right: px(12.0),
            bottom_left: px(12.0),
        }
    );
    assert_eq!(find_radii(&draws, rgb(0x222222)), Corners::all(px(12.0)));

    let root = ui.root(view)?;
    let children: Vec<_> = ui.children(view, root)?.collect();
    let refined_child = ui.children(view, children[4])?.next().unwrap();
    assert_eq!(
        ui.geometry(view, refined_child)
            .expect("refined child geometry")
            .origin,
        Origin {
            x: px(3.0),
            y: px(12.0),
        }
    );

    Ok(())
}

#[test]
fn node_event_handlers_chain_and_respect_short_circuiting() -> Result<()> {
    let mut ui = Ui::new();
    let log: Rc<RefCell<Vec<&'static str>>> = Default::default();
    let click_log1 = Rc::clone(&log);
    let click_log2 = Rc::clone(&log);
    let key_log1 = Rc::clone(&log);
    let key_log2 = Rc::clone(&log);
    let focus_log1 = Rc::clone(&log);
    let focus_log2 = Rc::clone(&log);
    let sem_log1 = Rc::clone(&log);
    let sem_log2 = Rc::clone(&log);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(100.0))
            .h(px(40.0))
            .focusable()
            .semantic_actions([SemanticActionKind::Increment, SemanticActionKind::Decrement])
            .on_click(move |_| {
                click_log1.borrow_mut().push("click1");
                Ok(())
            })
            .on_click(move |_| {
                click_log2.borrow_mut().push("click2");
                Ok(())
            })
            .on_focus(move |_| {
                focus_log1.borrow_mut().push("focus1");
                Ok(())
            })
            .on_focus(move |_| {
                focus_log2.borrow_mut().push("focus2");
                Ok(())
            })
            .on_key_down(move |event, cx| {
                key_log1.borrow_mut().push("key1");
                if event.key == Key::Enter {
                    cx.prevent_default();
                }
                Ok(())
            })
            .on_key_down(move |_, _| {
                key_log2.borrow_mut().push("key2");
                Ok(())
            })
            .on_semantic_action(move |action, _| {
                sem_log1.borrow_mut().push("sem1");
                Ok(matches!(action, SemanticAction::Increment))
            })
            .on_semantic_action(move |action, _| {
                sem_log2.borrow_mut().push("sem2");
                Ok(matches!(action, SemanticAction::Decrement))
            })
    }))?;

    accept(&mut ui, view, 100.0, 40.0)?;
    let root = ui.root(view)?;

    // Click runs both listeners in registration order (and focuses node, firing both focus listeners).
    ui.dispatch_pointer(view, Down(mouse(10.0, 10.0), Primary))?;
    ui.dispatch_pointer(view, Up(mouse(10.0, 10.0), Primary))?;
    assert!(log.borrow().contains(&"focus1"));
    assert!(log.borrow().contains(&"focus2"));
    assert!(log.borrow().windows(2).any(|w| w == ["click1", "click2"]));

    // KeyDown without prevent_default runs both; with prevent_default short-circuits second.
    log.borrow_mut().clear();
    ui.dispatch_key(view, &key_down(Key::Space))?;
    assert_eq!(&*log.borrow(), &["key1", "key2"]);

    log.borrow_mut().clear();
    ui.dispatch_key(view, &key_down(Key::Enter))?;
    assert_eq!(&*log.borrow(), &["key1"]);

    // SemanticAction returning Ok(true) short-circuits; Ok(false) falls through to second.
    log.borrow_mut().clear();
    assert!(ui.dispatch_semantic_action(view, root, SemanticAction::Increment)?);
    assert_eq!(&*log.borrow(), &["sem1"]);

    log.borrow_mut().clear();
    assert!(ui.dispatch_semantic_action(view, root, SemanticAction::Decrement)?);
    assert_eq!(&*log.borrow(), &["sem1", "sem2"]);

    Ok(())
}

#[test]
fn large_subtree_unmount_releases_subscriptions_and_preserves_remaining_reactivity() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let accent = ui.context().signal(rgb(0x224466));

    let view = ui.mount(component(move |_| {
        div()
            .w(px(200.0))
            .h(px(200.0))
            .bg(accent)
            .child_when(open, move || {
                component(move |cx| {
                    let derived_bg = cx
                        .derived(move |r| Ok(*r.read(accent)?))
                        .expect("derived accent");
                    div().children((0..200).map(move |_| {
                        div()
                            .size(px(4.0))
                            .bind_style(derived_bg, false, |c, s| s.bg(*c).rounded(px(2.0)))
                    }))
                })
            })
    }))?;

    accept(&mut ui, view, 200.0, 200.0)?;
    for _ in 0..3 {
        ui.context().set(open, false)?;
        accept(&mut ui, view, 200.0, 200.0)?;
        ui.context().set(open, true)?;
        accept(&mut ui, view, 200.0, 200.0)?;
    }
    ui.context().set(open, false)?;
    accept(&mut ui, view, 200.0, 200.0)?;

    // Remaining root node still reacts to accent after high-water-mark shrink.
    ui.context().set(accent, rgb(0xaa3355))?;
    let draws = accept(&mut ui, view, 200.0, 200.0)?;
    assert_eq!(draws.len(), 1);
    assert!(matches!(
        &draws[0],
        Draw::Fill { fill, .. } if *fill == Fill::from(rgb(0xaa3355))
    ));
    Ok(())
}

#[test]
fn bind_base_style_yields_to_fixed_property_and_overlay_overrides() -> Result<()> {
    let mut ui = Ui::new();
    let base_radius = ui.context().signal(px(12.0));
    let user_width = ui.context().signal(px(70.0));
    let overlay_bg = ui.context().signal(rgb(0x11aa44));

    let view = ui.mount(component(move |_| {
        div().items_start().child(
            div()
                .h(px(30.0))
                .bind_base_style(base_radius, true, |&r, style| {
                    style.w(px(40.0)).bg(rgb(0x222222)).rounded(r)
                })
                .w(user_width)
                .rounded_tl(px(0.0))
                .bind_style(overlay_bg, false, |&bg, style| style.bg(bg)),
        )
    }))?;

    let draws = accept(&mut ui, view, 200.0, 100.0)?;
    let root = ui.root(view)?;
    let box_node = ui.children(view, root)?.next().unwrap();
    assert_eq!(
        ui.geometry(view, box_node)
            .expect("box geometry")
            .metrics
            .size
            .width,
        px(70.0)
    );
    assert!(draws.iter().any(|d| matches!(
        d,
        Draw::Fill { fill, corner_radii, .. }
            if *fill == Fill::from(rgb(0x11aa44))
                && *corner_radii == Corners {
                    top_left: px(0.0),
                    top_right: px(12.0),
                    bottom_right: px(12.0),
                    bottom_left: px(12.0),
                }
    )));

    // Updating base_radius still updates the 3 non-overridden corners while keeping fixed tl=0 and user_width=90.
    ui.context().set(base_radius, px(6.0))?;
    ui.context().set(user_width, px(90.0))?;
    let draws = accept(&mut ui, view, 200.0, 100.0)?;
    assert_eq!(
        ui.geometry(view, box_node)
            .expect("box geometry")
            .metrics
            .size
            .width,
        px(90.0)
    );
    assert!(draws.iter().any(|d| matches!(
        d,
        Draw::Fill { corner_radii, .. }
            if *corner_radii == Corners {
                top_left: px(0.0),
                top_right: px(6.0),
                bottom_right: px(6.0),
                bottom_left: px(6.0),
            }
    )));
    Ok(())
}

#[test]
fn bind_base_style_text_color_with_transition_overrides_inherited_signal_color() -> Result<()> {
    use std::time::Duration;

    use solor::{Ink, Transition, TransitionProperty, text};

    let mut ui = Ui::new();
    let page_fg = ui.context().signal(rgb(0x111111));
    let label_fg = ui.context().signal(rgb(0xffffff));

    let view = ui.mount(component(move |_| {
        div().text_color(page_fg).child(
            text("Selected")
                .bind_base_style(label_fg, false, |&fg, s| s.text_color(fg))
                .transition(
                    [TransitionProperty::TextColor],
                    Transition::new(Duration::from_millis(100)),
                ),
        )
    }))?;

    let draws = accept(&mut ui, view, 200.0, 60.0)?;
    let text_ink = |draws: &[Draw]| {
        draws.iter().find_map(|d| match d {
            Draw::Text { color, .. } => Some(color.clone()),
            _ => None,
        })
    };
    assert_eq!(text_ink(&draws), Some(Ink::Solid(rgb(0xffffff))));

    ui.context().set(label_fg, rgb(0x224466))?;
    let draws = accept(&mut ui, view, 200.0, 60.0)?;
    assert_eq!(text_ink(&draws), Some(Ink::Solid(rgb(0xffffff))));

    ui.dispatch_frame(view, Duration::ZERO)?;
    accept(&mut ui, view, 200.0, 60.0)?;
    ui.dispatch_frame(view, Duration::from_millis(200))?;
    let draws = accept(&mut ui, view, 200.0, 60.0)?;
    assert_eq!(text_ink(&draws), Some(Ink::Solid(rgb(0x224466))));
    Ok(())
}

#[test]
fn bind_style_toggling_hidden_keeps_pointer_frame_focus_and_visibility_in_sync() -> Result<()> {
    let mut ui = Ui::new();
    let group = ui.context().signal(0_u8);
    let compact_hidden = ui.context().signal(true);
    let nested_visible = ui.context().signal(true);
    let clicks = Rc::new(RefCell::new(0_usize));
    let clicks_cb = Rc::clone(&clicks);

    let view = ui.mount(component(move |_| {
        let clicks_cb = Rc::clone(&clicks_cb);
        div()
            .flex_row()
            .items_start()
            // Initially visible toolbar toggled to `.hidden()` via bind_style(affects_layout = true)
            .child(
                div()
                    .w(px(60.0))
                    .h(px(40.0))
                    .bg(rgb(0x112233))
                    .bind_style(
                        group,
                        true,
                        |&active, s| {
                            if active == 0 { s } else { s.hidden() }
                        },
                    )
                    .child(
                        div()
                            .size(px(40.0))
                            .focusable()
                            .auto_focus()
                            .on_click(move |_| {
                                *clicks_cb.borrow_mut() += 1;
                                Ok(())
                            }),
                    ),
            )
            // Initially `.hidden()` toolbar toggled visible/hidden even when affects_layout = false
            .child(div().w(px(60.0)).h(px(40.0)).bg(rgb(0x445566)).bind_style(
                compact_hidden,
                false,
                |&hidden, s| {
                    if hidden { s.hidden() } else { s }
                },
            ))
            // Batch binding switching to dynamic `Visibility::When(nested_visible)`
            .child(div().w(px(60.0)).h(px(40.0)).bg(rgb(0x778899)).bind_style(
                group,
                false,
                move |&active, s| {
                    if active == 1 {
                        s.visibility(solor::style::Visibility::When(nested_visible))
                    } else {
                        s
                    }
                },
            ))
    }))?;

    let has_fill = |draws: &[Draw], color: solor::Rgba| {
        draws
            .iter()
            .any(|d| matches!(d, Draw::Fill { fill, .. } if *fill == Fill::from(color)))
    };

    // Initial state: group 0 visible & auto-focused, compact hidden, third visible.
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    assert!(has_fill(&draws, rgb(0x112233)));
    assert!(!has_fill(&draws, rgb(0x445566)));
    assert!(has_fill(&draws, rgb(0x778899)));
    assert!(ui.focused(view)?.is_some());

    ui.dispatch_pointer(view, Down(mouse(15.0, 15.0), Primary))?;
    ui.dispatch_pointer(view, Up(mouse(15.0, 15.0), Primary))?;
    assert_eq!(*clicks.borrow(), 1);

    // Switch group 0 -> 1: first toolbar becomes Display::None; PointerFrame must succeed and focus clears.
    ui.context().set(group, 1)?;
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    let _ = ui.prepare_pointer_frame(view)?;
    assert!(!has_fill(&draws, rgb(0x112233)));
    assert!(ui.focused(view)?.is_none());

    // Clicking former bounds does not reach the hidden child.
    ui.dispatch_pointer(view, Down(mouse(15.0, 15.0), Primary))?;
    ui.dispatch_pointer(view, Up(mouse(15.0, 15.0), Primary))?;
    assert_eq!(*clicks.borrow(), 1);

    // Nested Visibility::When installed via bind_style tracks nested_visible changes.
    ui.context().set(nested_visible, false)?;
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    assert!(!has_fill(&draws, rgb(0x778899)));
    ui.context().set(nested_visible, true)?;
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    assert!(has_fill(&draws, rgb(0x778899)));

    // Toggle compact_hidden false -> true even with affects_layout = false.
    ui.context().set(compact_hidden, false)?;
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    let _ = ui.prepare_pointer_frame(view)?;
    assert!(has_fill(&draws, rgb(0x445566)));

    ui.context().set(compact_hidden, true)?;
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    let _ = ui.prepare_pointer_frame(view)?;
    assert!(!has_fill(&draws, rgb(0x445566)));

    // Switch group back 1 -> 0: first toolbar reappears with valid geometry and pointer hit-testing.
    ui.context().set(group, 0)?;
    let draws = accept(&mut ui, view, 300.0, 100.0)?;
    assert!(has_fill(&draws, rgb(0x112233)));
    ui.dispatch_pointer(view, Down(mouse(15.0, 15.0), Primary))?;
    ui.dispatch_pointer(view, Up(mouse(15.0, 15.0), Primary))?;
    assert_eq!(*clicks.borrow(), 2);
    Ok(())
}
