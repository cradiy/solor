//! Viewport overlay portals, anchor positioning, LIFO dismiss stack, and modal isolation.
use std::cell::RefCell;
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AnchorHandle, AnchorOptions, IntoElement, Overlay, OverlayAlignment, OverlayPlacement,
    OverlayPosition, ParentElement, Render, ScrollHandle, Signal, Styled, Ui, ViewId, component,
    div,
    keyboard::{Key, KeyDownContext, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Origin, Size},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Scroll, Up},
        PointerKind, PointerSample, ScrollDelta,
    },
    provide_context, px,
    semantics::{Role, SemanticNodeId},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct OverlayTheme(&'static str);

struct OverlayContextProbe {
    seen_render: Signal<Option<&'static str>>,
    seen_click: Signal<Option<&'static str>>,
}

impl Render for OverlayContextProbe {
    fn render(self, cx: &mut solor::Context<'_>) -> impl IntoElement {
        let theme = cx.use_context::<OverlayTheme>().map(|t| t.0);
        let _ = cx.set(self.seen_render, theme);
        let target = self.seen_click;
        div().w(px(120.0)).h(px(60.0)).on_click(move |cx| {
            let click_theme = cx.use_context::<OverlayTheme>().map(|t| t.0);
            cx.set(target, click_theme)
        })
    }
}

fn pointer_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn key_down(key: Key) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

#[test]
fn portal_escapes_overflow_clip_inherits_scoped_context_and_unmounts_with_declarer() -> Result<()> {
    let mut ui = Ui::new();
    let declarer_mounted = ui.context().signal(true);
    let overlay_open = ui.context().signal(true);
    let render_theme = ui.context().signal(None);
    let click_theme = ui.context().signal(None);

    let view = ui.mount(component(move |_| {
        provide_context(
            OverlayTheme("outer"),
            div()
                .w(px(300.0))
                .h(px(300.0))
                .child_when(declarer_mounted, move || {
                    provide_context(
                        OverlayTheme("shadowed"),
                        div().w(px(40.0)).h(px(40.0)).overflow_hidden().overlay(
                            Overlay::new(overlay_open, move || OverlayContextProbe {
                                seen_render: render_theme,
                                seen_click: click_theme,
                            })
                            .position(OverlayPosition::Centered),
                        ),
                    )
                }),
        )
    }))?;

    accept(&mut ui, view, 300.0, 300.0)?;

    // Overlay inherited the declarer's shadowed ContextScope on render.
    assert_eq!(*ui.context().read(render_theme)?, Some("shadowed"));

    // Overlay centered inside 300x300 viewport is at (90, 120)..(210, 180),
    // far outside the clipped 40x40 declarer box at (0, 0)..(40, 40).
    let click_center = pointer_sample(1, 150.0, 150.0);
    ui.dispatch_pointer(view, Down(click_center, Primary))?;
    ui.dispatch_pointer(view, Up(click_center, Primary))?;
    assert_eq!(*ui.context().read(click_theme)?, Some("shadowed"));

    // Reset click signal and unmount declarer branch -> overlay closes cleanly and stops receiving hits.
    ui.context().set(click_theme, None)?;
    ui.context().set(declarer_mounted, false)?;
    accept(&mut ui, view, 300.0, 300.0)?;

    ui.dispatch_pointer(view, Down(click_center, Primary))?;
    ui.dispatch_pointer(view, Up(click_center, Primary))?;
    assert_eq!(*ui.context().read(click_theme)?, None);

    Ok(())
}

#[test]
fn anchored_overlay_positions_flips_clamps_matches_width_and_tracks_scroll() -> Result<()> {
    let mut ui = Ui::new();
    let anchor = AnchorHandle::new();
    let overlay_open = ui.context().signal(true);
    let scroll_handle = ScrollHandle::new();

    // Case 1: Anchor placed near bottom-right inside a 400x300 viewport:
    // Top margin leaves plenty of room above, bottom leaves none => flips Below -> Above,
    // and clamps within viewport_padding (8px) on the right edge.
    let top_spacer = ui.context().signal(px(230.0));
    let left_spacer = ui.context().signal(px(300.0));
    let match_width = ui.context().signal(false);

    // Mount anchored overlay configured Below + Start + flip=true + clamp=true.
    let anchor_handle = anchor;
    let overlay_clicks = ui.context().signal(0);
    let view = ui.mount(component(move |_| {
        div().w(px(400.0)).h(px(300.0)).child(
            div()
                .w(px(400.0))
                .h(px(300.0))
                .child(div().h(top_spacer).w(px(1.0)))
                .child(
                    div()
                        .flex_row()
                        .child(div().w(left_spacer).h(px(1.0)))
                        .child(div().track_anchor(anchor_handle).w(px(80.0)).h(px(30.0))),
                )
                .overlay(
                    Overlay::new(overlay_open, move || {
                        div()
                            .w(px(150.0))
                            .h(px(60.0))
                            .on_click(move |cx| cx.update(overlay_clicks, |n| *n += 1))
                    })
                    .anchored(
                        anchor_handle,
                        AnchorOptions::new()
                            .placement(OverlayPlacement::Below)
                            .alignment(OverlayAlignment::Start)
                            .gap(px(4.0))
                            .viewport_padding(px(8.0))
                            .flip(true)
                            .clamp(true),
                    ),
                ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 300.0)?;
    // Anchor at (300, 230, 80x30). Below would be y=264..324 (overflows 292), so flips to Above:
    // y = 230 - 4 - 60 = 166.
    // X starts at 300, width 150 => right 450 > max_x(392) => clamped to 392 - 150 = 242!
    let hit_flipped = pointer_sample(1, 250.0, 175.0);
    ui.dispatch_pointer(view, Down(hit_flipped, Primary))?;
    ui.dispatch_pointer(view, Up(hit_flipped, Primary))?;
    assert_eq!(*ui.context().read(overlay_clicks)?, 1);

    // Case 2: match_anchor_width + scroll container offset tracking.
    ui.unmount(view)?;
    let _ = match_width;
    let scrolled_clicks = ui.context().signal(0);
    let scroll_view = ui.mount(component(move |_| {
        div().w(px(300.0)).h(px(200.0)).child(
            div()
                .w(px(300.0))
                .h(px(150.0))
                .overflow_y_scroll()
                .track_scroll(&scroll_handle)
                .child(
                    div()
                        .w(px(300.0))
                        .h(px(500.0))
                        .child(div().h(px(100.0)).w(px(1.0)))
                        .child(
                            div().track_anchor(anchor).w(px(120.0)).h(px(25.0)).overlay(
                                Overlay::new(true, move || {
                                    div()
                                        .h(px(30.0))
                                        .on_click(move |cx| cx.update(scrolled_clicks, |n| *n += 1))
                                })
                                .anchored(
                                    anchor,
                                    AnchorOptions::new()
                                        .placement(OverlayPlacement::Below)
                                        .gap(px(5.0))
                                        .match_anchor_width(true),
                                ),
                            ),
                        ),
                ),
        )
    }))?;

    accept(&mut ui, scroll_view, 300.0, 200.0)?;
    // Anchor initially at (0, 100, 120x25). Overlay width matches 120, y = 100 + 25 + 5 = 130.
    // Click at x=110 (within 120px anchor width), y=140:
    let before_scroll = pointer_sample(1, 110.0, 140.0);
    ui.dispatch_pointer(scroll_view, Down(before_scroll, Primary))?;
    ui.dispatch_pointer(scroll_view, Up(before_scroll, Primary))?;
    assert_eq!(*ui.context().read(scrolled_clicks)?, 1);

    // Scroll down by 40px -> anchor moves to y = 60..85, overlay moves to y = 90..120!
    ui.dispatch_pointer(
        scroll_view,
        Scroll(
            pointer_sample(1, 50.0, 50.0),
            ScrollDelta {
                x: px(0.0),
                y: px(40.0),
            },
        ),
    )?;
    let frame = ui.prepare_pointer_frame(scroll_view)?;
    ui.accept_pointer_frame(frame)?;

    let after_scroll = pointer_sample(1, 110.0, 100.0);
    ui.dispatch_pointer(scroll_view, Down(after_scroll, Primary))?;
    ui.dispatch_pointer(scroll_view, Up(after_scroll, Primary))?;
    assert_eq!(*ui.context().read(scrolled_clicks)?, 2);

    // Clicking the old pre-scroll y=140 misses the overlay!
    ui.dispatch_pointer(scroll_view, Down(before_scroll, Primary))?;
    ui.dispatch_pointer(scroll_view, Up(before_scroll, Primary))?;
    assert_eq!(*ui.context().read(scrolled_clicks)?, 2);

    Ok(())
}

#[test]
fn dismiss_stack_lifo_escape_outside_pointer_and_modal_isolation() -> Result<()> {
    let mut ui = Ui::new();
    let modal_open = ui.context().signal(false);
    let popover_open = ui.context().signal(false);
    let standalone_popover_open = ui.context().signal(false);
    let toast_open = ui.context().signal(false);
    let passthrough_open = ui.context().signal(false);
    let consume_input_escape = ui.context().signal(false);

    let dismiss_log: Rc<RefCell<Vec<&'static str>>> = Default::default();
    let log_modal = Rc::clone(&dismiss_log);
    let log_popover = Rc::clone(&dismiss_log);
    let log_standalone = Rc::clone(&dismiss_log);
    let log_toast = Rc::clone(&dismiss_log);
    let log_pass = Rc::clone(&dismiss_log);

    let trigger_clicks = ui.context().signal(0);
    let bg_clicks = ui.context().signal(0);
    let bg_hovers = ui.context().signal(0);
    let bg_scrolls = ui.context().signal(0);

    let view = ui.mount(component(move |_| {
        div().w(px(400.0)).h(px(300.0)).child(
            // Background controls: trigger (0..80, 0..30), bg button (0..80, 40..70), scrollable area (0..80, 80..150)
            div()
                .w(px(200.0))
                .h(px(200.0))
                .child(
                    div()
                        .focusable()
                        .role(Role::Button)
                        .label("Trigger")
                        .w(px(80.0))
                        .h(px(30.0))
                        .on_click(move |cx| cx.update(trigger_clicks, |n| *n += 1)),
                )
                .child(
                    div()
                        .focusable()
                        .role(Role::Button)
                        .label("Background")
                        .w(px(80.0))
                        .h(px(30.0))
                        .mt(px(10.0))
                        .on_hover(move |entered, cx| {
                            if entered {
                                cx.update(bg_hovers, |n| *n += 1)?;
                            }
                            Ok(())
                        })
                        .on_click(move |cx| cx.update(bg_clicks, |n| *n += 1)),
                )
                .child(
                    div()
                        .w(px(80.0))
                        .h(px(70.0))
                        .mt(px(10.0))
                        .on_scroll(move |_, cx| cx.update(bg_scrolls, |n| *n += 1)),
                )
                .overlay(
                    Overlay::new(modal_open, move || {
                        div()
                            .w(px(200.0))
                            .h(px(140.0))
                            .role(Role::Dialog)
                            .label("Confirm Dialog")
                            .child(
                                div()
                                    .auto_focus()
                                    .role(Role::Button)
                                    .label("ModalInput")
                                    .w(px(100.0))
                                    .h(px(30.0))
                                    .on_key_down(move |event, cx: &mut KeyDownContext<'_>| {
                                        if event.key == Key::Named(NamedKey::Escape)
                                            && *cx.read(consume_input_escape)?
                                        {
                                            cx.prevent_default();
                                        }
                                        Ok(())
                                    }),
                            )
                            .child(
                                div()
                                    .focusable()
                                    .role(Role::Button)
                                    .label("ModalSecond")
                                    .w(px(100.0))
                                    .h(px(30.0)),
                            )
                            .overlay({
                                let log_popover = Rc::clone(&log_popover);
                                Overlay::new(popover_open, move || {
                                    div()
                                        .w(px(100.0))
                                        .h(px(60.0))
                                        .role(Role::Menu)
                                        .label("SubPopover")
                                })
                                .position(OverlayPosition::Centered)
                                .on_dismiss(move |cx| {
                                    log_popover.borrow_mut().push("popover");
                                    cx.set(popover_open, false)
                                })
                            })
                    })
                    .position(OverlayPosition::Centered)
                    .modal(true)
                    .on_dismiss(move |cx| {
                        log_modal.borrow_mut().push("modal");
                        cx.set(modal_open, false)
                    }),
                )
                .overlay(
                    // Non-dismissing passive Toast stacked on top
                    Overlay::new(toast_open, || div().w(px(120.0)).h(px(30.0)))
                        .position(OverlayPosition::Viewport)
                        .dismiss_on_escape(false)
                        .dismiss_on_outside_pointer(false)
                        .on_dismiss(move |cx| {
                            log_toast.borrow_mut().push("toast");
                            cx.set(toast_open, false)
                        }),
                )
                .overlay(
                    // Default non-modal popover (consumes outside click)
                    Overlay::new(standalone_popover_open, || div().w(px(100.0)).h(px(40.0)))
                        .position(OverlayPosition::Centered)
                        .on_dismiss(move |cx| {
                            log_standalone.borrow_mut().push("standalone");
                            cx.set(standalone_popover_open, false)
                        }),
                )
                .overlay(
                    // Non-modal popover with consume_outside_pointer(false)
                    Overlay::new(passthrough_open, || div().w(px(100.0)).h(px(40.0)))
                        .position(OverlayPosition::Centered)
                        .consume_outside_pointer(false)
                        .on_dismiss(move |cx| {
                            log_pass.borrow_mut().push("passthrough");
                            cx.set(passthrough_open, false)
                        }),
                ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 300.0)?;
    let content_root = ui.root(view)?;
    let root_container = ui.children(view, content_root)?.next().expect("container");
    let container_children: Vec<_> = ui.children(view, root_container)?.collect();
    let trigger_node = container_children[0];
    ui.focus(view, trigger_node)?;
    assert_eq!(ui.focused(view)?, Some(trigger_node));

    // Open modal -> background blurs, modal .auto_focus() gets focus, Tab stays trapped in modal,
    // background is hidden from SemanticTree (only window root + dialog remain), background input blocked.
    ui.context().set(modal_open, true)?;
    accept(&mut ui, view, 400.0, 300.0)?;

    let modal_first = ui.focused(view)?.expect("modal auto_focus");
    assert_ne!(modal_first, trigger_node);
    let modal_second = ui.focus_next(view)?.expect("second modal button");
    assert_ne!(modal_second, trigger_node);
    // Tab wraps strictly back to modal_first (does not escape to Trigger/Background).
    assert_eq!(ui.focus_next(view)?, Some(modal_first));

    let sem = ui.semantic_tree(view)?;
    assert_eq!(sem.root, SemanticNodeId::Element(content_root));
    assert!(
        !sem.nodes
            .values()
            .any(|n| matches!(n.label.as_deref(), Some("Trigger" | "Background")))
    );
    assert!(
        sem.nodes
            .values()
            .any(|n| n.label.as_deref() == Some("Confirm Dialog"))
    );

    // Hover & scroll & click over background must all be blocked while modal is active.
    ui.dispatch_pointer(view, Move(pointer_sample(1, 20.0, 50.0)))?;
    ui.dispatch_pointer(
        view,
        Scroll(
            pointer_sample(1, 20.0, 100.0),
            ScrollDelta {
                x: px(0.0),
                y: px(10.0),
            },
        ),
    )?;
    assert_eq!(*ui.context().read(bg_hovers)?, 0);
    assert_eq!(*ui.context().read(bg_scrolls)?, 0);

    // Focused input consuming Escape via prevent_default() prevents modal dismissal.
    ui.context().set(consume_input_escape, true)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
    ui.flush()?;
    assert!(dismiss_log.borrow().is_empty());
    ui.context().set(consume_input_escape, false)?;

    // Open popover (under modal) + non-dismissing passive toast (above both).
    ui.context().set(popover_open, true)?;
    ui.context().set(toast_open, true)?;
    accept(&mut ui, view, 400.0, 300.0)?;

    // Escape skips passive Toast, dismisses topmost dismissable Popover (not Modal underneath)!
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    assert_eq!(&*dismiss_log.borrow(), &["popover"]);
    accept(&mut ui, view, 400.0, 300.0)?;

    // Next Escape skips passive Toast and dismisses Modal -> focus restores to Trigger!
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    assert_eq!(&*dismiss_log.borrow(), &["popover", "modal"]);
    accept(&mut ui, view, 400.0, 300.0)?;
    assert_eq!(ui.focused(view)?, Some(trigger_node));

    // Close toast and verify modal-off semantic tree sees background again.
    ui.context().set(toast_open, false)?;
    accept(&mut ui, view, 400.0, 300.0)?;
    let sem_restored = ui.semantic_tree(view)?;
    assert!(
        sem_restored
            .nodes
            .values()
            .any(|n| n.label.as_deref() == Some("Trigger"))
    );

    // Default non-modal overlay with dismiss_on_outside_pointer(true) consumes the outside click so Trigger does not fire.
    ui.context().set(standalone_popover_open, true)?;
    accept(&mut ui, view, 400.0, 300.0)?;
    let click_trigger = pointer_sample(1, 20.0, 15.0);
    ui.dispatch_pointer(view, Down(click_trigger, Primary))?;
    ui.dispatch_pointer(view, Up(click_trigger, Primary))?;
    ui.flush()?;
    assert_eq!(*ui.context().read(trigger_clicks)?, 0);
    assert_eq!(&*dismiss_log.borrow(), &["popover", "modal", "standalone"]);

    // Non-modal overlay with consume_outside_pointer(false): outside click dismisses AND clicks Background!
    ui.context().set(passthrough_open, true)?;
    accept(&mut ui, view, 400.0, 300.0)?;
    let click_bg = pointer_sample(1, 20.0, 50.0);
    ui.dispatch_pointer(view, Down(click_bg, Primary))?;
    ui.dispatch_pointer(view, Up(click_bg, Primary))?;
    ui.flush()?;
    assert_eq!(
        &*dismiss_log.borrow(),
        &["popover", "modal", "standalone", "passthrough"]
    );
    assert_eq!(*ui.context().read(bg_clicks)?, 1);

    Ok(())
}

#[test]
fn point_anchored_overlay_positions_flips_clamps_and_tracks_signal_updates() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let point = ui.context().signal(Origin {
        x: px(320.0),
        y: px(250.0),
    });
    let clicks = ui.context().signal(0);

    let view = ui.mount(component(move |_| {
        div().w(px(400.0)).h(px(300.0)).overlay(
            Overlay::new(open, move || {
                div()
                    .w(px(140.0))
                    .h(px(60.0))
                    .on_click(move |cx| cx.update(clicks, |n| *n += 1))
            })
            .at_point(
                point,
                AnchorOptions::new()
                    .placement(OverlayPlacement::Below)
                    .alignment(OverlayAlignment::Start)
                    .gap(px(0.0))
                    .viewport_padding(px(8.0))
                    .flip(true)
                    .clamp(true),
            ),
        )
    }))?;

    // At (320, 250) inside 400x300 with 140x60 popup and 8px padding:
    // Below (250..310 > 292) flips to Above -> y = 250 - 60 = 190.
    // Right (320..460 > 392) clamps -> x = 392 - 140 = 252.
    accept(&mut ui, view, 400.0, 300.0)?;
    let hit_initial = pointer_sample(1, 260.0, 200.0);
    ui.dispatch_pointer(view, Down(hit_initial, Primary))?;
    ui.dispatch_pointer(view, Up(hit_initial, Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 1);

    // Move point while open to (40, 50) -> fits below at (40, 50)..(180, 110).
    ui.context().set(
        point,
        Origin {
            x: px(40.0),
            y: px(50.0),
        },
    )?;
    accept(&mut ui, view, 400.0, 300.0)?;

    let hit_moved = pointer_sample(1, 60.0, 70.0);
    ui.dispatch_pointer(view, Down(hit_moved, Primary))?;
    ui.dispatch_pointer(view, Up(hit_moved, Primary))?;
    assert_eq!(*ui.context().read(clicks)?, 2);

    Ok(())
}

#[test]
fn non_modal_overlay_auto_focus_transfers_and_restores_focus() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let panel_keys = ui.context().signal(0);

    let view = ui.mount(component(move |_| {
        div().w(px(300.0)).h(px(200.0)).child(
            div()
                .w(px(100.0))
                .h(px(30.0))
                .focusable()
                .label("Trigger")
                .role(Role::Button)
                .on_click(move |cx| cx.set(open, true))
                .overlay(
                    Overlay::new(open, move || {
                        div()
                            .w(px(140.0))
                            .h(px(60.0))
                            .focusable()
                            .auto_focus()
                            .role(Role::Menu)
                            .on_key_down(move |event, cx| {
                                if event.key == Key::Named(NamedKey::ArrowDown) {
                                    cx.update(panel_keys, |n| *n += 1)?;
                                    cx.prevent_default();
                                }
                                Ok(())
                            })
                    })
                    .restore_focus(true)
                    .on_dismiss(move |cx| cx.set(open, false)),
                ),
        )
    }))?;

    accept(&mut ui, view, 300.0, 200.0)?;
    let root = ui.root(view)?;
    let trigger = ui.children(view, root)?.next().unwrap();

    // Focus trigger and click it to open non-modal overlay.
    ui.focus(view, trigger)?;
    assert_eq!(ui.focused(view)?, Some(trigger));
    let click_trigger = pointer_sample(1, 20.0, 15.0);
    ui.dispatch_pointer(view, Down(click_trigger, Primary))?;
    ui.dispatch_pointer(view, Up(click_trigger, Primary))?;
    accept(&mut ui, view, 300.0, 200.0)?;

    // Focus automatically transferred to the .auto_focus() panel inside the non-modal overlay.
    let focused_inside = ui.focused(view)?;
    assert!(focused_inside.is_some());
    assert_ne!(focused_inside, Some(trigger));

    // Key press reaches the panel, and Escape dismisses + restores focus back to trigger.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    assert_eq!(*ui.context().read(panel_keys)?, 1);

    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 300.0, 200.0)?;
    assert_eq!(ui.focused(view)?, Some(trigger));

    Ok(())
}

#[test]
fn overlay_ignore_declarer_on_outside_pointer_keeps_open_on_anchor_click() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let anchor = AnchorHandle::new();

    let view = ui.mount(component(move |_| {
        div()
            .w(px(320.0))
            .h(px(240.0))
            .flex()
            .flex_col()
            .child(
                div().w(px(200.0)).h(px(40.0)).track_anchor(anchor).overlay(
                    Overlay::new(open, move || div().w(px(200.0)).h(px(80.0)))
                        .anchored(anchor, AnchorOptions::new())
                        .dismiss_on_outside_pointer(true)
                        .ignore_declarer_on_outside_pointer(true)
                        .on_dismiss(move |cx| cx.set(open, false)),
                ),
            )
            .child(div().w(px(200.0)).h(px(80.0)))
    }))?;

    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(*ui.context().read(open)?);

    // Click inside declarer (top-left 200x40 anchor) -> stays open.
    let inside_declarer = pointer_sample(1, 50.0, 20.0);
    ui.dispatch_pointer(view, Down(inside_declarer, Primary))?;
    ui.dispatch_pointer(view, Up(inside_declarer, Primary))?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(*ui.context().read(open)?);

    // Click outside both overlay (below anchor at y=40..120) and declarer -> dismisses.
    let outside_all = pointer_sample(1, 50.0, 180.0);
    ui.dispatch_pointer(view, Down(outside_all, Primary))?;
    ui.dispatch_pointer(view, Up(outside_all, Primary))?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(!*ui.context().read(open)?);

    Ok(())
}

#[test]
fn dismiss_top_overlay_respects_lifo_toast_and_modal_barrier() -> Result<()> {
    let mut ui = Ui::new();
    let lower_open = ui.context().signal(false);
    let upper_open = ui.context().signal(false);
    let toast_open = ui.context().signal(false);
    let locked_modal_open = ui.context().signal(false);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(320.0))
            .h(px(240.0))
            .overlay(
                Overlay::new(lower_open, || div().w(px(100.0)).h(px(60.0)))
                    .modal(true)
                    .dismiss_on_escape(true)
                    .on_dismiss(move |cx| cx.set(lower_open, false)),
            )
            .overlay(
                Overlay::new(upper_open, || div().w(px(80.0)).h(px(40.0)))
                    .modal(false)
                    .dismiss_on_escape(true)
                    .on_dismiss(move |cx| cx.set(upper_open, false)),
            )
            .overlay(
                Overlay::new(toast_open, || div().w(px(80.0)).h(px(30.0)))
                    .modal(false)
                    .dismiss_on_escape(false),
            )
            .overlay(
                Overlay::new(locked_modal_open, || div().w(px(120.0)).h(px(80.0)))
                    .modal(true)
                    .dismiss_on_escape(false),
            )
    }))?;

    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(!ui.has_dismissible_overlay(view));
    assert!(!ui.dismiss_top_overlay(view)?);

    // Non-modal non-dismissible overlay (such as a toast) does not intercept back dismissal.
    ui.context().set(toast_open, true)?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(!ui.has_dismissible_overlay(view));
    assert!(!ui.dismiss_top_overlay(view)?);

    // Open two dismissible overlays beneath the toast -> dismisses LIFO (upper, then lower).
    ui.context().set(lower_open, true)?;
    accept(&mut ui, view, 320.0, 240.0)?;
    ui.context().set(upper_open, true)?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(ui.has_dismissible_overlay(view));

    assert!(ui.dismiss_top_overlay(view)?);
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(!*ui.context().read(upper_open)?);
    assert!(*ui.context().read(lower_open)?);
    assert!(ui.has_dismissible_overlay(view));

    // A non-dismissible modal on top blocks dismissing lower overlays.
    ui.context().set(locked_modal_open, true)?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(!ui.has_dismissible_overlay(view));
    assert!(!ui.dismiss_top_overlay(view)?);
    assert!(*ui.context().read(lower_open)?);

    // Closing the locked modal restores dismissal of the lower overlay.
    ui.context().set(locked_modal_open, false)?;
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(ui.has_dismissible_overlay(view));
    assert!(ui.dismiss_top_overlay(view)?);
    accept(&mut ui, view, 320.0, 240.0)?;
    assert!(!*ui.context().read(lower_open)?);
    assert!(!ui.has_dismissible_overlay(view));

    Ok(())
}
