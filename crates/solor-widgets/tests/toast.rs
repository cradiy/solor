//! Integration tests for [`Toast`], [`ToastHandle`], and [`ToastHost`].
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, NodeId, Styled, Transform2D, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::{Edges, Origin, Size},
    platform::{SurfaceRect, WindowInsets},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticNodeId},
};
use solor_widgets::{
    Button, ResolveContext, ThemeRuntime, ThemeStore, Toast, ToastHandle, ToastHost, ToastKind,
    ToastPart, ToastPlacement, Token, WidgetStyled, default_styles, default_theme, provide_theme,
    provide_window_insets,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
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

fn find_nodes_by_role(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<NodeId>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![tree.root];
    while let Some(id) = stack.pop() {
        let Some(sem) = tree.nodes.get(&id) else {
            continue;
        };
        if sem.role == role
            && let SemanticNodeId::Element(node) = id
        {
            out.push(node);
        }
        for &child in sem.children.iter().rev() {
            stack.push(child);
        }
    }
    Ok(out)
}

fn view_rect(ui: &Ui, view: ViewId, target: NodeId) -> Result<SurfaceRect> {
    let tree = ui.semantic_tree(view)?;
    tree.nodes
        .get(&SemanticNodeId::Element(target))
        .and_then(|n| n.bounds)
        .ok_or_else(|| anyhow::anyhow!("laid-out bounds not found for node"))
}

#[test]
fn toast_recipe_validates_parts_variants_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    let recipe = styles.recipe("toast")?;
    for part in ["message", "description", "icon", "close"] {
        assert!(recipe.parts.contains(part), "missing toast part {part}");
    }

    let mut ui = Ui::new();
    let handle = {
        let mut cx = ui.context();
        ToastHandle::new(&mut cx)
    };

    for mode in ["light", "dark"] {
        let context = ResolveContext::new(&theme, mode, "neutral")?;
        for variant in ["info", "success", "warning", "error", "loading"] {
            ToastHost::new(handle.clone())
                .variant(variant)
                .part(ToastPart::Message, |s| s.font_weight(600))
                .part(ToastPart::Description, |s| s.text_size(px(12.0)))
                .part(ToastPart::Icon, |s| s.text_color(Token::new("primary")))
                .part(ToastPart::Close, |s| s.text_color(Token::new("foreground")))
                .validate(&context, &styles)?;
        }

        assert!(
            ToastHost::new(handle.clone())
                .variant("unknown_variant")
                .validate(&context, &styles)
                .is_err()
        );
        assert!(
            ToastHost::new(handle.clone())
                .part(ToastPart::Icon, |s| s
                    .text_color(Token::new("unknown_color")))
                .validate(&context, &styles)
                .is_err()
        );
    }

    // Loading kind defaults to no timeout unless explicitly overridden afterward.
    let loading = Toast::new("Syncing").kind(ToastKind::Loading);
    assert_eq!(loading.configured_timeout(), None);
    let timed_loading = Toast::new("Syncing")
        .kind(ToastKind::Loading)
        .timeout(Some(Duration::from_secs(2)));
    assert_eq!(
        timed_loading.configured_timeout(),
        Some(Duration::from_secs(2))
    );
    Ok(())
}

#[test]
fn toast_host_queue_max_visible_update_dismiss_and_clear() -> Result<()> {
    let handle_slot: Rc<std::cell::Cell<Option<ToastHandle>>> = Rc::new(std::cell::Cell::new(None));
    let mut ui = Ui::new();
    let view = {
        let handle_slot = Rc::clone(&handle_slot);
        ui.mount(component(move |cx| {
            let store = ThemeStore::new(default_theme(), "light").unwrap();
            let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();
            let handle = ToastHandle::new(cx);
            handle_slot.set(Some(handle.clone()));

            provide_theme(
                runtime,
                div().w_full().h_full().child(
                    ToastHost::new(handle)
                        .placement(ToastPlacement::BottomRight)
                        .max_visible(2)
                        .animated(false),
                ),
            )
        }))?
    };

    accept(&mut ui, view, 800.0, 600.0)?;
    let handle = handle_slot.take().expect("toast handle");

    let (id1, id2, id3) = {
        let mut cx = ui.context();
        let a = handle.show(Toast::new("Uploading").kind(ToastKind::Loading), &mut cx)?;
        let b = handle.show(
            Toast::new("Draft saved").description("Local cache updated."),
            &mut cx,
        )?;
        let c = handle.show(Toast::new("Third queued").kind(ToastKind::Info), &mut cx)?;
        (a, b, c)
    };
    accept(&mut ui, view, 800.0, 600.0)?;

    assert_eq!(handle.visible_count(), 2);
    assert_eq!(handle.pending_count(), 1);
    assert!(handle.contains(id1) && handle.contains(id2) && handle.contains(id3));
    assert_eq!(find_nodes_by_role(&ui, view, Role::Status)?.len(), 2);

    // Update id1 from Loading -> Success in place.
    {
        let mut cx = ui.context();
        assert!(
            handle.update_toast(
                id1,
                Toast::new("Upload complete")
                    .description("All chunks stored.")
                    .kind(ToastKind::Success),
                &mut cx,
            )?
        );
    }
    accept(&mut ui, view, 800.0, 600.0)?;
    {
        let tree = ui.semantic_tree(view)?;
        let labels: Vec<Option<&str>> = find_nodes_by_role(&ui, view, Role::Status)?
            .into_iter()
            .map(|n| tree.get(n).and_then(|s| s.label.as_deref()))
            .collect();
        assert!(labels.contains(&Some("Upload complete")));
        assert!(labels.contains(&Some("Draft saved")));
    }

    // Dismissing id1 promotes queued id3 immediately (animated = false).
    {
        let mut cx = ui.context();
        assert!(handle.dismiss(id1, &mut cx)?);
        assert!(!handle.dismiss(id1, &mut cx)?);
    }
    accept(&mut ui, view, 800.0, 600.0)?;
    assert_eq!(handle.visible_count(), 2);
    assert_eq!(handle.pending_count(), 0);
    assert!(!handle.contains(id1));
    assert!(handle.contains(id3));

    // Clear removes all queued and visible entries.
    {
        let mut cx = ui.context();
        handle.clear(&mut cx)?;
    }
    accept(&mut ui, view, 800.0, 600.0)?;
    assert_eq!(handle.visible_count(), 0);
    assert_eq!(find_nodes_by_role(&ui, view, Role::Status)?.len(), 0);

    Ok(())
}

#[test]
fn toast_close_button_keyboard_and_non_modal_passthrough() -> Result<()> {
    let bg_clicks = Rc::new(Cell::new(0usize));
    let handle_slot: Rc<Cell<Option<ToastHandle>>> = Rc::new(Cell::new(None));

    let mut ui = Ui::new();
    let view = {
        let bg_clicks = Rc::clone(&bg_clicks);
        let handle_slot = Rc::clone(&handle_slot);
        ui.mount(component(move |cx| {
            let store = ThemeStore::new(default_theme(), "light").unwrap();
            let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();
            let handle = ToastHandle::new(cx);
            handle_slot.set(Some(handle.clone()));

            provide_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .p(px(24.0))
                    .flex()
                    .items_start()
                    .child(Button::new("Background Action").on_press(move |_| {
                        bg_clicks.set(bg_clicks.get() + 1);
                        Ok(())
                    }))
                    .child(
                        ToastHost::new(handle)
                            .placement(ToastPlacement::BottomRight)
                            .animated(false),
                    ),
            )
        }))?
    };

    accept(&mut ui, view, 800.0, 600.0)?;
    let handle = handle_slot.take().expect("toast handle");
    let (id1, id2) = {
        let mut cx = ui.context();
        let id1 = handle.show(Toast::new("First notice"), &mut cx)?;
        let id2 = handle.show(Toast::new("Second notice"), &mut cx)?;
        (id1, id2)
    };
    accept(&mut ui, view, 800.0, 600.0)?;

    // Clicking background button passes straight through non-modal ToastHost viewport.
    let bg_btn = {
        let tree = ui.semantic_tree(view)?;
        find_nodes_by_role(&ui, view, Role::Button)?
            .into_iter()
            .find(|&n| tree.get(n).and_then(|s| s.label.as_deref()) == Some("Background Action"))
            .expect("background button")
    };
    let bg_rect = view_rect(&ui, view, bg_btn)?;
    let bx = bg_rect.origin.x.get() + bg_rect.size.width.get() * 0.5;
    let by = bg_rect.origin.y.get() + bg_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, bx, by), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, bx, by), Primary))?;
    accept(&mut ui, view, 800.0, 600.0)?;
    assert_eq!(bg_clicks.get(), 1);

    // Clicking first close button dismisses one toast.
    let close_buttons: Vec<NodeId> = {
        let tree = ui.semantic_tree(view)?;
        find_nodes_by_role(&ui, view, Role::Button)?
            .into_iter()
            .filter(|&n| {
                tree.get(n).and_then(|s| s.label.as_deref()) == Some("Dismiss notification")
            })
            .collect()
    };
    assert_eq!(close_buttons.len(), 2);

    let c0_rect = view_rect(&ui, view, close_buttons[0])?;
    let cx0 = c0_rect.origin.x.get() + c0_rect.size.width.get() * 0.5;
    let cy0 = c0_rect.origin.y.get() + c0_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Move(mouse_sample(2, cx0, cy0)))?;
    ui.dispatch_pointer(view, Down(mouse_sample(2, cx0, cy0), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, cx0, cy0), Primary))?;
    accept(&mut ui, view, 800.0, 600.0)?;
    assert_eq!(handle.visible_count(), 1);
    assert!(!(handle.contains(id1) && handle.contains(id2)));

    // Focusing remaining close button and pressing Escape dismisses the second toast.
    let remaining_close = {
        let tree = ui.semantic_tree(view)?;
        find_nodes_by_role(&ui, view, Role::Button)?
            .into_iter()
            .find(|&n| tree.get(n).and_then(|s| s.label.as_deref()) == Some("Dismiss notification"))
            .expect("remaining close button")
    };
    ui.focus(view, remaining_close)?;
    accept(&mut ui, view, 800.0, 600.0)?;
    ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?;
    accept(&mut ui, view, 800.0, 600.0)?;
    assert_eq!(handle.visible_count(), 0);

    Ok(())
}

fn collect_group_layers(draws: &[Draw], out: &mut Vec<(Option<Transform2D>, u8)>) {
    for draw in draws {
        if let Draw::Group {
            transform,
            alpha,
            draws,
            ..
        } = draw
        {
            out.push((*transform, *alpha));
            collect_group_layers(draws, out);
        }
    }
}

#[test]
fn toast_animation_immediate_first_frame_and_flip_shift() -> Result<()> {
    let handle_slot: Rc<Cell<Option<ToastHandle>>> = Rc::new(Cell::new(None));
    let mut ui = Ui::new();
    let view = {
        let handle_slot = Rc::clone(&handle_slot);
        ui.mount(component(move |cx| {
            let store = ThemeStore::new(default_theme(), "light").unwrap();
            let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();
            let handle = ToastHandle::new(cx);
            handle_slot.set(Some(handle.clone()));

            provide_theme(
                runtime,
                div().w_full().h_full().child(
                    ToastHost::new(handle)
                        .placement(ToastPlacement::BottomRight)
                        .transition_duration(Duration::from_millis(80))
                        .animated(true),
                ),
            )
        }))?
    };

    accept(&mut ui, view, 800.0, 600.0)?;
    let handle = handle_slot.take().expect("toast handle");

    // Push first animated toast: immediate first-frame lead gives non-zero alpha and requests animation frames.
    let id1 = {
        let mut cx = ui.context();
        handle.show(Toast::new("First animated notice"), &mut cx)?
    };
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(800.0),
            height: px(600.0),
        },
    )?;
    let frame1 = ui.record_frame(view)?;
    assert!(
        frame1.requests_animation_frame(),
        "animated toast should request frames while entering"
    );
    let (draws1, pointer1) = frame1.into_parts();
    ui.accept_pointer_frame(pointer1)?;

    let mut layers1 = Vec::new();
    collect_group_layers(&draws1, &mut layers1);
    let first_alpha = layers1
        .iter()
        .find_map(|(t, a)| (t.is_some() && *a < 255).then_some(*a))
        .unwrap_or(0);
    assert!(
        first_alpha > 20,
        "animated enter should paint immediately on first frame (alpha={first_alpha}, layers={layers1:?})"
    );

    // Push a second toast, wait past enter, dismiss id1, and advance past id1's exit duration
    // so id1 leaves the stack layout and id2 receives a negative-Y FLIP shift as it glides down.
    let id2 = {
        let mut cx = ui.context();
        handle.show(Toast::new("Second animated notice"), &mut cx)?
    };
    accept(&mut ui, view, 800.0, 600.0)?;
    {
        let mut cx = ui.context();
        assert!(handle.dismiss(id1, &mut cx)?);
    }
    accept(&mut ui, view, 800.0, 600.0)?;

    std::thread::sleep(Duration::from_millis(95));
    ui.dispatch_frame(view, Duration::from_millis(95))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(800.0),
            height: px(600.0),
        },
    )?;
    let frame2 = ui.record_frame(view)?;
    let (draws2, pointer2) = frame2.into_parts();
    ui.accept_pointer_frame(pointer2)?;

    let mut layers2 = Vec::new();
    collect_group_layers(&draws2, &mut layers2);
    let has_negative_shift = layers2.iter().any(|(t, _)| t.is_some_and(|m| m.ty < -10.0));
    assert!(
        has_negative_shift && handle.contains(id2) && !handle.contains(id1),
        "surviving bottom toast should receive negative Y FLIP offset when lower card finishes exiting: layers={layers2:?}"
    );

    Ok(())
}

#[test]
fn toast_host_avoids_safe_area_and_ime_insets() -> Result<()> {
    let handle_slot: Rc<Cell<Option<ToastHandle>>> = Rc::new(Cell::new(None));
    let mut ui = Ui::new();
    let insets = ui.context().signal(WindowInsets {
        safe_area: Edges {
            top: px(50.0),
            right: px(12.0),
            bottom: px(28.0),
            left: px(12.0),
        },
        ime: Edges {
            bottom: px(240.0),
            ..Edges::default()
        },
        consumed: Edges::default(),
    });
    let view = {
        let slot = Rc::clone(&handle_slot);
        ui.mount(component(move |cx| {
            let handle = ToastHandle::new(cx);
            slot.set(Some(handle.clone()));
            provide_window_insets(
                insets,
                div().w(px(400.0)).h(px(800.0)).child(
                    ToastHost::new(handle)
                        .placement(ToastPlacement::Bottom)
                        .margin(px(16.0))
                        .animated(false),
                ),
            )
        }))?
    };

    accept(&mut ui, view, 400.0, 800.0)?;
    let handle = handle_slot.take().expect("toast handle");
    {
        let mut cx = ui.context();
        handle.show(Toast::new("Saved above IME"), &mut cx)?;
    }
    accept(&mut ui, view, 400.0, 800.0)?;

    let card = find_nodes_by_role(&ui, view, Role::Status)?[0];
    let rect = view_rect(&ui, view, card)?;
    // Bottom edge must clear IME (240px) + margin (16px).
    assert!(rect.origin.y.get() + rect.size.height.get() <= 800.0 - 240.0 - 16.0 + 0.5);

    Ok(())
}
