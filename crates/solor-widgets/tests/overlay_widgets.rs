//! Integration tests for [`Dialog`], [`AlertDialog`], and [`Popover`].
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, NodeId, OverlayPlacement, Styled, Transform2D, Ui, ViewId, component, div,
    keyboard::{Key, KeyBinding, KeyEvent, KeyState, Modifier, Modifiers, NamedKey},
    layout::{Edges, Size},
    platform::{SurfaceRect, WindowInsets},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticNodeId},
    text,
    text::{TextInputEvent, TextInputState},
};
use solor_widgets::{
    AlertDialog, BuiltinIcon, Button, ControlSize, Dialog, DialogPart, Popover, PopoverPart,
    ResolveContext, TextArea, TextInput, ThemeRuntime, ThemeStore, Token, WidgetIcons,
    WidgetStyled, default_styles, default_theme, key_context, provide_icons, provide_theme,
    provide_window_insets,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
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

fn find_button_bounds(ui: &Ui, view: ViewId, label: &str) -> Result<SurfaceRect> {
    let tree = ui.semantic_tree(view)?;
    let node = tree
        .nodes
        .values()
        .find(|n| n.role == Role::Button && n.label.as_deref() == Some(label))
        .expect("matching semantic button");
    Ok(node.bounds.expect("laid-out button bounds"))
}

fn find_dialog_bounds(ui: &Ui, view: ViewId, role: Role, label: &str) -> Result<SurfaceRect> {
    let tree = ui.semantic_tree(view)?;
    let node = tree
        .nodes
        .values()
        .find(|n| n.role == role && n.label.as_deref() == Some(label))
        .expect("matching dialog/popover semantic node");
    Ok(node.bounds.expect("laid-out dialog bounds"))
}

#[test]
fn dialog_and_popover_recipes_validate_parts_variants_sizes_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    let mut ui = Ui::new();
    let dummy_open = ui.context().signal(false);

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;

        for variant in ["default", "alert", "wide"] {
            let d = Dialog::new(dummy_open)
                .variant(variant)
                .part(DialogPart::Backdrop, |s| s.opacity(0.9))
                .part(DialogPart::Surface, |s| s.p(px(24.0)))
                .part(DialogPart::Header, |s| s.gap(px(6.0)))
                .part(DialogPart::Title, |s| s.font_weight(700))
                .part(DialogPart::Description, |s| s.text_size(px(13.0)))
                .part(DialogPart::Body, |s| s.gap(px(10.0)))
                .part(DialogPart::Footer, |s| s.gap(px(12.0)))
                .part(DialogPart::CloseButton, |s| s.w(px(30.0)).h(px(30.0)));
            d.validate(&ctx, &styles)?;
        }
        assert!(
            Dialog::new(dummy_open)
                .variant("missing")
                .validate(&ctx, &styles)
                .is_err()
        );
        assert!(
            Dialog::new(dummy_open)
                .part(DialogPart::Surface, |s| s.bg(Token::new("unknown_token")))
                .validate(&ctx, &styles)
                .is_err()
        );

        let a = AlertDialog::new(dummy_open, "Delete?").variant("alert");
        a.validate(&ctx, &styles)?;

        for variant in ["default", "compact"] {
            let p = Popover::new("Info", |_| div())
                .variant(variant)
                .part(PopoverPart::Popup, |s| s.p(px(16.0)))
                .part(PopoverPart::Header, |s| s.gap(px(4.0)))
                .part(PopoverPart::Title, |s| s.font_weight(700))
                .part(PopoverPart::Description, |s| s.text_size(px(12.0)))
                .part(PopoverPart::Body, |s| s.gap(px(8.0)))
                .part(PopoverPart::CloseButton, |s| s.w(px(26.0)).h(px(26.0)));
            p.validate(&ctx, &styles)?;
        }
        assert!(
            Popover::new("Info", |_| div())
                .variant("missing")
                .validate(&ctx, &styles)
                .is_err()
        );
    }

    let open_wide = ui.context().signal(true);
    let view = ui.mount(component(move |cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        provide_theme(
            runtime,
            div().w(px(800.0)).h(px(600.0)).child(
                Dialog::new(open_wide)
                    .variant("wide")
                    .size(ControlSize::Lg)
                    .title("Wide"),
            ),
        )
    }))?;

    accept(&mut ui, view, 800.0, 600.0)?;
    let rect = find_dialog_bounds(&ui, view, Role::Dialog, "Wide")?;
    assert!(rect.size.width >= px(500.0));

    Ok(())
}

#[test]
fn dialog_modal_isolation_focus_trap_backdrop_escape_and_close_button() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let bg_clicks = ui.context().signal(0usize);
    let close_events = ui.context().signal(0usize);
    let open_events = ui.context().signal(Vec::<bool>::new());

    let view = ui.mount(component(move |_| {
        div()
            .w(px(700.0))
            .h(px(500.0))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(Button::new("Open Dialog").on_press(move |cx| cx.set(open, true)))
            .child(
                Button::new("Background Action")
                    .on_press(move |cx| cx.update_in_place(bg_clicks, |n| *n += 1)),
            )
            .child(
                Dialog::new(open)
                    .title("Settings")
                    .description("Modal focus isolation test")
                    .width(px(320.0))
                    .on_close(move |cx| cx.update_in_place(close_events, |n| *n += 1))
                    .on_open_change(move |v, cx| cx.update_in_place(open_events, |log| log.push(v)))
                    .body(|| div().child(Button::new("First Action")))
                    .footer(move || Button::new("Save Action")),
            )
    }))?;

    accept(&mut ui, view, 700.0, 500.0)?;
    let open_btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
    let bg_rect = find_button_bounds(&ui, view, "Background Action")?;
    let open_rect = find_button_bounds(&ui, view, "Open Dialog")?;

    ui.focus(view, open_btn)?;
    let click_open = mouse_sample(
        1,
        open_rect.origin.x.get() + 12.0,
        open_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_open, Primary))?;
    ui.dispatch_pointer(view, Up(click_open, Primary))?;
    accept(&mut ui, view, 700.0, 500.0)?;

    let dialog_node = find_nodes_by_role(&ui, view, Role::Dialog)?[0];
    assert_eq!(ui.focused(view)?, Some(dialog_node));

    // Semantic tree hides background buttons while modal is open.
    let sem = ui.semantic_tree(view)?;
    assert!(
        !sem.nodes
            .values()
            .any(|n| n.label.as_deref() == Some("Background Action"))
    );

    // Tab cycles strictly among modal elements (Close, First Action, Save Action, Dialog) and never escapes to background.
    let mut visited = Vec::new();
    for _ in 0..5 {
        let next = ui.focus_next(view)?.expect("modal focus trap target");
        assert_ne!(next, open_btn);
        visited.push(next);
    }
    assert!(visited.len() == 5);

    // Click inside empty surface area (near center) does NOT dismiss via backdrop!
    let dialog_rect = find_dialog_bounds(&ui, view, Role::Dialog, "Settings")?;
    let inside_click = mouse_sample(
        1,
        dialog_rect.origin.x.get() + 12.0,
        dialog_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(inside_click, Primary))?;
    ui.dispatch_pointer(view, Up(inside_click, Primary))?;
    accept(&mut ui, view, 700.0, 500.0)?;
    assert!(*ui.context().read(open)?);

    // Clicking background coordinates hits backdrop scrim -> closes dialog cleanly without firing Background Action.
    let scrim_click = mouse_sample(
        1,
        bg_rect.origin.x.get() + 10.0,
        bg_rect.origin.y.get() + 10.0,
    );
    ui.dispatch_pointer(view, Down(scrim_click, Primary))?;
    ui.dispatch_pointer(view, Up(scrim_click, Primary))?;
    accept(&mut ui, view, 700.0, 500.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(bg_clicks)?, 0);
    assert_eq!(*ui.context().read(close_events)?, 1);
    assert_eq!(ui.focused(view)?, Some(open_btn));

    // Reopen and close using Close icon button -> restores focus and fires callbacks.
    ui.context().set(open, true)?;
    accept(&mut ui, view, 700.0, 500.0)?;
    let close_rect = find_button_bounds(&ui, view, "Close")?;
    let click_close = mouse_sample(
        1,
        close_rect.origin.x.get() + 8.0,
        close_rect.origin.y.get() + 8.0,
    );
    ui.dispatch_pointer(view, Down(click_close, Primary))?;
    ui.dispatch_pointer(view, Up(click_close, Primary))?;
    accept(&mut ui, view, 700.0, 500.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(close_events)?, 2);
    assert_eq!(ui.focused(view)?, Some(open_btn));

    // Reopen and close via Escape.
    ui.context().set(open, true)?;
    accept(&mut ui, view, 700.0, 500.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 700.0, 500.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(close_events)?, 3);
    assert_eq!(*ui.context().read(open_events)?, vec![false, false, false]);

    Ok(())
}

#[test]
fn alert_dialog_defaults_non_backdrop_dismiss_focuses_safe_button_and_callbacks() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let confirmed = ui.context().signal(0usize);
    let cancelled = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(640.0))
            .h(px(480.0))
            .p(px(20.0))
            .child(Button::new("Trigger Alert").on_press(move |cx| cx.set(open, true)))
            .child(
                AlertDialog::new(open, "Delete Item?")
                    .description("This cannot be undone.")
                    .confirm_label("Delete")
                    .cancel_label("Keep")
                    .destructive(true)
                    .on_confirm(move |cx| cx.update_in_place(confirmed, |n| *n += 1))
                    .on_cancel(move |cx| cx.update_in_place(cancelled, |n| *n += 1)),
            )
    }))?;

    accept(&mut ui, view, 640.0, 480.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::Button)?[0];
    ui.focus(view, trigger)?;
    ui.context().set(open, true)?;
    accept(&mut ui, view, 640.0, 480.0)?;

    // Destructive AlertDialog automatically focuses the safe "Keep" button!
    assert_eq!(find_nodes_by_role(&ui, view, Role::AlertDialog)?.len(), 1);
    let focused_id = ui.focused(view)?.expect("auto_focus on safe button");
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.get(focused_id).unwrap().label.as_deref(), Some("Keep"));

    // Pressing Enter activates focused "Keep" button -> cancels & restores focus to trigger.
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 640.0, 480.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(cancelled)?, 1);
    assert_eq!(*ui.context().read(confirmed)?, 0);
    assert_eq!(ui.focused(view)?, Some(trigger));

    // Reopen: clicking outside scrim does NOT close AlertDialog (close_on_backdrop defaults to false),
    // then clicking "Delete" fires on_confirm ONLY, closes dialog, and restores focus.
    ui.context().set(open, true)?;
    accept(&mut ui, view, 640.0, 480.0)?;
    let scrim_click = mouse_sample(1, 10.0, 10.0);
    ui.dispatch_pointer(view, Down(scrim_click, Primary))?;
    ui.dispatch_pointer(view, Up(scrim_click, Primary))?;
    accept(&mut ui, view, 640.0, 480.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(*ui.context().read(cancelled)?, 1);

    let delete_rect = find_button_bounds(&ui, view, "Delete")?;
    let click_delete = mouse_sample(
        1,
        delete_rect.origin.x.get() + 12.0,
        delete_rect.origin.y.get() + 10.0,
    );
    ui.dispatch_pointer(view, Down(click_delete, Primary))?;
    ui.dispatch_pointer(view, Up(click_delete, Primary))?;
    accept(&mut ui, view, 640.0, 480.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(confirmed)?, 1);
    assert_eq!(*ui.context().read(cancelled)?, 1);
    assert_eq!(ui.focused(view)?, Some(trigger));

    Ok(())
}

#[test]
fn popover_anchored_trigger_content_close_outside_dismiss_and_escape() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let open_events = ui.context().signal(Vec::<bool>::new());
    let outside_clicks = ui.context().signal(0usize);

    let custom_icons = WidgetIcons::default().clear(BuiltinIcon::Minus);

    let view = ui.mount(component(move |_| {
        provide_icons(
            custom_icons.clone(),
            div()
                .w(px(640.0))
                .h(px(420.0))
                .p(px(20.0))
                .flex()
                .flex_row()
                .items_start()
                .gap(px(280.0))
                .child(
                    Popover::new("Inspect", move |trigger| {
                        div().flex().flex_col().gap(px(8.0)).child(
                            Button::new("Dismiss Inside").on_press(move |cx| trigger.close(cx)),
                        )
                    })
                    .title("Inspector")
                    .show_close_button(true)
                    .placement(OverlayPlacement::Below)
                    .open(open)
                    .on_open_change(move |v, cx| {
                        cx.update_in_place(open_events, |log| log.push(v))
                    }),
                )
                .child(
                    Button::new("Outside Button")
                        .on_press(move |cx| cx.update_in_place(outside_clicks, |n| *n += 1)),
                ),
        )
    }))?;

    accept(&mut ui, view, 640.0, 420.0)?;
    let buttons = find_nodes_by_role(&ui, view, Role::Button)?;
    let trigger = buttons[0];
    let trigger_rect = find_button_bounds(&ui, view, "Inspect")?;
    let outside_rect = find_button_bounds(&ui, view, "Outside Button")?;

    ui.focus(view, trigger)?;
    assert_eq!(
        ui.semantic_tree(view)?.get(trigger).unwrap().expanded,
        Some(false)
    );

    // ArrowDown opens popover and updates expanded state + focus.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::ArrowDown)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(
        ui.semantic_tree(view)?.get(trigger).unwrap().expanded,
        Some(true)
    );

    let pop_rect = find_dialog_bounds(&ui, view, Role::Dialog, "Inspector")?;
    assert!(pop_rect.origin.y >= trigger_rect.origin.y + trigger_rect.size.height);

    // Clicking Dismiss Inside closes popover via PopoverTrigger::close and restores focus to trigger.
    let inside_rect = find_button_bounds(&ui, view, "Dismiss Inside")?;
    let click_inside = mouse_sample(
        1,
        inside_rect.origin.x.get() + 12.0,
        inside_rect.origin.y.get() + 10.0,
    );
    ui.dispatch_pointer(view, Down(click_inside, Primary))?;
    ui.dispatch_pointer(view, Up(click_inside, Primary))?;
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.focused(view)?, Some(trigger));

    // Click trigger to reopen, then click Outside Button -> closes without firing Outside Button.
    let click_trigger = mouse_sample(
        1,
        trigger_rect.origin.x.get() + 12.0,
        trigger_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_trigger, Primary))?;
    ui.dispatch_pointer(view, Up(click_trigger, Primary))?;
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(*ui.context().read(open)?);

    let click_outside = mouse_sample(
        1,
        outside_rect.origin.x.get() + 12.0,
        outside_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_outside, Primary))?;
    ui.dispatch_pointer(view, Up(click_outside, Primary))?;
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(outside_clicks)?, 0);
    assert_eq!(
        *ui.context().read(open_events)?,
        vec![true, false, true, false]
    );

    // Reopen and dismiss via Escape -> restores focus to trigger.
    ui.dispatch_pointer(view, Down(click_trigger, Primary))?;
    ui.dispatch_pointer(view, Up(click_trigger, Primary))?;
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 640.0, 420.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.focused(view)?, Some(trigger));

    Ok(())
}

#[test]
fn dialog_with_nested_popover_uses_lifo_escape_and_restores_focus() -> Result<()> {
    let mut ui = Ui::new();
    let dialog_open = ui.context().signal(false);
    let popover_open = ui.context().signal(false);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(720.0))
            .h(px(520.0))
            .p(px(20.0))
            .child(Button::new("Open Outer Dialog").on_press(move |cx| cx.set(dialog_open, true)))
            .child(
                Dialog::new(dialog_open)
                    .title("Outer Dialog")
                    .show_close_button(false)
                    .body(move || {
                        Popover::new("Help Details", |_| div().child("Contextual explanation"))
                            .title("Help")
                            .open(popover_open)
                    }),
            )
    }))?;

    accept(&mut ui, view, 720.0, 520.0)?;
    let outer_btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
    ui.focus(view, outer_btn)?;

    // Open Dialog -> focus enters Dialog; Tab/focus Help Details button and open nested Popover.
    ui.context().set(dialog_open, true)?;
    accept(&mut ui, view, 720.0, 520.0)?;
    assert_eq!(find_nodes_by_role(&ui, view, Role::Dialog)?.len(), 1);

    let help_btn = find_nodes_by_role(&ui, view, Role::Button)?[0];
    let help_rect = find_button_bounds(&ui, view, "Help Details")?;
    ui.focus(view, help_btn)?;
    let click_help = mouse_sample(
        1,
        help_rect.origin.x.get() + 12.0,
        help_rect.origin.y.get() + 12.0,
    );
    ui.dispatch_pointer(view, Down(click_help, Primary))?;
    ui.dispatch_pointer(view, Up(click_help, Primary))?;
    accept(&mut ui, view, 720.0, 520.0)?;

    assert!(*ui.context().read(popover_open)?);
    assert_eq!(find_nodes_by_role(&ui, view, Role::Dialog)?.len(), 2);

    // First Escape closes ONLY nested Popover and restores focus to Help Details inside Dialog!
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 720.0, 520.0)?;
    assert!(!*ui.context().read(popover_open)?);
    assert!(*ui.context().read(dialog_open)?);
    assert_eq!(ui.focused(view)?, Some(help_btn));

    // Second Escape closes Dialog and restores focus back to Open Outer Dialog button!
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 720.0, 520.0)?;
    assert!(!*ui.context().read(dialog_open)?);
    assert_eq!(ui.focused(view)?, Some(outer_btn));

    Ok(())
}

#[test]
fn dialog_body_scrollport_preserves_focus_ring_clearance_and_clamps_tall_content() -> Result<()> {
    // Case 1: Focus ring clearance around TextInput inside scrollable Dialog body.
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let project_name = ui.context().signal(TextInputState::new("Solor Desktop"));

    let view = ui.mount(component(move |_| {
        div().w(px(800.0)).h(px(600.0)).child(
            Dialog::new(open)
                .title("Project Settings")
                .description("Update metadata for this workspace before publishing.")
                .body(move || {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(text("Project Name").text_size(px(13.0)).font_weight(500))
                        .child(TextInput::new(project_name).full_width(true))
                })
                .footer(|| Button::new("Save Changes")),
        )
    }))?;

    accept(&mut ui, view, 800.0, 600.0)?;

    let dialog_node = find_nodes_by_role(&ui, view, Role::Dialog)?[0];
    let dialog_rect = find_dialog_bounds(&ui, view, Role::Dialog, "Project Settings")?;
    let children: Vec<NodeId> = ui.children(view, dialog_node)?.collect();
    assert_eq!(
        children.len(),
        3,
        "dialog should have header, body, and footer"
    );
    let body_container = children[1];
    let body_container_geom = ui
        .geometry(view, body_container)
        .expect("laid-out dialog body container geometry");
    let body_node = ui
        .children(view, body_container)?
        .next()
        .expect("dialog body viewport child");
    let body_geom = ui
        .geometry(view, body_node)
        .expect("laid-out dialog body geometry");
    let body_left = dialog_rect.origin.x + body_container_geom.origin.x + body_geom.origin.x;
    let body_top = dialog_rect.origin.y + body_container_geom.origin.y + body_geom.origin.y;
    let body_right = body_left + body_geom.metrics.size.width;
    let body_bottom = body_top + body_geom.metrics.size.height;

    let tree = ui.semantic_tree(view)?;
    let input_rect = tree
        .nodes
        .values()
        .find(|n| n.role == Role::TextInput)
        .and_then(|n| n.bounds)
        .expect("laid-out TextInput bounds inside dialog body");

    assert!(input_rect.size.height > px(0.0));
    assert!(input_rect.size.width > px(100.0));
    assert!(
        input_rect.origin.y >= body_top + px(4.0),
        "top focus ring clipped: input top {:?} vs body top {:?}",
        input_rect.origin.y,
        body_top,
    );
    assert!(
        input_rect.origin.y + input_rect.size.height + px(4.0) <= body_bottom,
        "bottom focus ring clipped: input bottom {:?} vs body bottom {:?}",
        input_rect.origin.y + input_rect.size.height,
        body_bottom,
    );
    assert!(
        input_rect.origin.x >= body_left + px(4.0),
        "left focus ring clipped: input left {:?} vs body left {:?}",
        input_rect.origin.x,
        body_left,
    );
    assert!(
        input_rect.origin.x + input_rect.size.width + px(4.0) <= body_right,
        "right focus ring clipped: input right {:?} vs body right {:?}",
        input_rect.origin.x + input_rect.size.width,
        body_right,
    );

    // Case 2: Constrained max_height scrollable dialog keeps footer visible while clamping body.
    let mut tall_ui = Ui::new();
    let tall_open = tall_ui.context().signal(true);

    let tall_view = tall_ui.mount(component(move |_| {
        div().w(px(800.0)).h(px(600.0)).child(
            Dialog::new(tall_open)
                .max_height(px(240.0))
                .title("Terms")
                .body(move || {
                    let mut rows = div().flex().flex_col().gap(px(8.0));
                    for idx in 1..=14 {
                        rows = rows.child(
                            text(format!("Clause {idx}: Scrollable dialog clause entry."))
                                .text_size(px(13.0)),
                        );
                    }
                    rows
                })
                .footer(|| Button::new("Close")),
        )
    }))?;

    accept(&mut tall_ui, tall_view, 800.0, 600.0)?;

    let tall_dialog_node = find_nodes_by_role(&tall_ui, tall_view, Role::Dialog)?[0];
    let tall_dialog_rect = find_dialog_bounds(&tall_ui, tall_view, Role::Dialog, "Terms")?;
    assert!(tall_dialog_rect.size.height <= px(241.0));

    let tall_children: Vec<NodeId> = tall_ui.children(tall_view, tall_dialog_node)?.collect();
    assert_eq!(tall_children.len(), 3);
    let tall_body_viewport = tall_ui
        .children(tall_view, tall_children[1])?
        .next()
        .expect("scrollable dialog body viewport");
    let tall_body_geom = tall_ui
        .geometry(tall_view, tall_body_viewport)
        .expect("laid-out scrollable dialog body geometry");
    assert!(tall_body_geom.metrics.size.height > px(0.0));
    assert!(tall_body_geom.content.height > tall_body_geom.metrics.size.height);

    let close_rect = find_button_bounds(&tall_ui, tall_view, "Close")?;
    assert!(
        close_rect.origin.y + close_rect.size.height
            <= tall_dialog_rect.origin.y + tall_dialog_rect.size.height,
        "footer button overflowed dialog surface: close bottom {:?} vs dialog bottom {:?}",
        close_rect.origin.y + close_rect.size.height,
        tall_dialog_rect.origin.y + tall_dialog_rect.size.height,
    );

    Ok(())
}

#[test]
fn dialog_default_enter_triggers_primary_button_and_respects_focus_and_opt_out() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let save_disabled = ui.context().signal(false);
    let name_state = ui.context().signal(TextInputState::new("Solor"));
    let notes_state = ui.context().signal(TextInputState::new("Line1"));
    let saves = ui.context().signal(0usize);
    let cancels = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div().w(px(720.0)).h(px(540.0)).child(
            Dialog::new(open)
                .title("Edit Workspace")
                .body(move || {
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(TextInput::new(name_state).accessible_label("Name"))
                        .child(TextArea::new(notes_state).accessible_label("Notes"))
                })
                .footer(move || {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(Button::new("Cancel").on_press(move |cx| {
                            cx.update_in_place(cancels, |n| *n += 1)?;
                            cx.set(open, false)
                        }))
                        .child(
                            Button::new("Save")
                                .variant("primary")
                                .disabled(save_disabled)
                                .on_press(move |cx| {
                                    cx.update_in_place(saves, |n| *n += 1)?;
                                    cx.set(open, false)
                                }),
                        )
                }),
        )
    }))?;

    accept(&mut ui, view, 720.0, 540.0)?;
    let dialog_node = find_nodes_by_role(&ui, view, Role::Dialog)?[0];
    assert_eq!(ui.focused(view)?, Some(dialog_node));

    // Repeated Enter key-down is ignored.
    let repeat_enter = KeyEvent {
        state: KeyState::Down,
        repeat: true,
        key: Key::Enter,
        modifiers: Modifiers::default(),
    };
    ui.dispatch_key(view, &repeat_enter)?;
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(*ui.context().read(saves)?, 0);

    // 1. Plain Enter on auto-focused dialog surface triggers the primary "Save" button.
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(saves)?, 1);
    assert_eq!(*ui.context().read(cancels)?, 0);

    // 2. Reopen, focus single-line TextInput (no on_submit) -> Enter triggers "Save".
    ui.context().set(open, true)?;
    accept(&mut ui, view, 720.0, 540.0)?;
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    ui.focus(view, input_node)?;
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(saves)?, 2);

    // 3. Reopen, focus multiline TextArea -> Enter inserts newline instead of triggering "Save".
    ui.context().set(open, true)?;
    accept(&mut ui, view, 720.0, 540.0)?;
    let area_node = find_nodes_by_role(&ui, view, Role::TextInput)?[1];
    ui.focus(view, area_node)?;
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(*ui.context().read(saves)?, 2);
    assert_eq!(ui.context().read(notes_state)?.text(), "Line1\n");

    // 4. Focusing "Cancel" and pressing Enter activates Cancel (does NOT trigger Save).
    let cancel_btn = find_nodes_by_role(&ui, view, Role::Button)?
        .into_iter()
        .find(|&id| {
            ui.semantic_tree(view)
                .ok()
                .and_then(|t| t.get(id).and_then(|s| s.label.clone()))
                .as_deref()
                == Some("Cancel")
        })
        .expect("Cancel button");
    ui.focus(view, cancel_btn)?;
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(cancels)?, 1);
    assert_eq!(*ui.context().read(saves)?, 2);

    // 5. Disabling primary "Save" blocks Enter from triggering either Save or Cancel.
    ui.context().set(save_disabled, true)?;
    ui.context().set(open, true)?;
    accept(&mut ui, view, 720.0, 540.0)?;
    ui.dispatch_key(view, &key_down(Key::Enter))?;
    accept(&mut ui, view, 720.0, 540.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(*ui.context().read(saves)?, 2);
    assert_eq!(*ui.context().read(cancels)?, 1);

    // 6. Explicitly disabling confirm_on_enter(false) suppresses surface/TextInput Enter,
    //    while focusing the Save button itself still activates it on Enter.
    let mut opt_out_ui = Ui::new();
    let oo_open = opt_out_ui.context().signal(true);
    let oo_name = opt_out_ui.context().signal(TextInputState::new("Solor"));
    let oo_saves = opt_out_ui.context().signal(0usize);
    let oo_view = opt_out_ui.mount(component(move |_| {
        div().w(px(720.0)).h(px(540.0)).child(
            Dialog::new(oo_open)
                .title("Edit Workspace")
                .confirm_on_enter(false)
                .body(move || TextInput::new(oo_name).accessible_label("Name"))
                .footer(move || {
                    Button::new("Save").variant("primary").on_press(move |cx| {
                        cx.update_in_place(oo_saves, |n| *n += 1)?;
                        cx.set(oo_open, false)
                    })
                }),
        )
    }))?;
    accept(&mut opt_out_ui, oo_view, 720.0, 540.0)?;
    opt_out_ui.dispatch_key(oo_view, &key_down(Key::Enter))?;
    accept(&mut opt_out_ui, oo_view, 720.0, 540.0)?;
    assert!(*opt_out_ui.context().read(oo_open)?);
    assert_eq!(*opt_out_ui.context().read(oo_saves)?, 0);

    let oo_input = find_nodes_by_role(&opt_out_ui, oo_view, Role::TextInput)?[0];
    opt_out_ui.focus(oo_view, oo_input)?;
    accept(&mut opt_out_ui, oo_view, 720.0, 540.0)?;
    opt_out_ui.dispatch_key(oo_view, &key_down(Key::Enter))?;
    accept(&mut opt_out_ui, oo_view, 720.0, 540.0)?;
    assert!(*opt_out_ui.context().read(oo_open)?);
    assert_eq!(*opt_out_ui.context().read(oo_saves)?, 0);

    let save_btn = find_nodes_by_role(&opt_out_ui, oo_view, Role::Button)?
        .into_iter()
        .find(|&id| {
            opt_out_ui
                .semantic_tree(oo_view)
                .ok()
                .and_then(|t| t.get(id).and_then(|s| s.label.clone()))
                .as_deref()
                == Some("Save")
        })
        .expect("Save button");
    opt_out_ui.focus(oo_view, save_btn)?;
    accept(&mut opt_out_ui, oo_view, 720.0, 540.0)?;
    assert!(opt_out_ui.dispatch_key(oo_view, &key_down(Key::Enter))?);
    accept(&mut opt_out_ui, oo_view, 720.0, 540.0)?;
    assert!(!*opt_out_ui.context().read(oo_open)?);
    assert_eq!(*opt_out_ui.context().read(oo_saves)?, 1);

    // 7. Explicit Dialog::on_confirm overrides footer discovery and can be disabled via confirm_on_enter(false).
    let mut explicit_ui = Ui::new();
    let ex_open = explicit_ui.context().signal(true);
    let ex_confirms = explicit_ui.context().signal(0usize);
    let ex_footer = explicit_ui.context().signal(0usize);
    let ex_view = explicit_ui.mount(component(move |_| {
        div().w(px(600.0)).h(px(400.0)).child(
            Dialog::new(ex_open)
                .title("Quick Action")
                .on_confirm(move |cx| {
                    cx.update_in_place(ex_confirms, |n| *n += 1)?;
                    cx.set(ex_open, false)
                })
                .footer(move || {
                    Button::new("Other")
                        .variant("primary")
                        .on_press(move |cx| cx.update_in_place(ex_footer, |n| *n += 1))
                }),
        )
    }))?;
    accept(&mut explicit_ui, ex_view, 600.0, 400.0)?;
    assert!(explicit_ui.dispatch_key(ex_view, &key_down(Key::Enter))?);
    accept(&mut explicit_ui, ex_view, 600.0, 400.0)?;
    assert!(!*explicit_ui.context().read(ex_open)?);
    assert_eq!(*explicit_ui.context().read(ex_confirms)?, 1);
    assert_eq!(*explicit_ui.context().read(ex_footer)?, 0);

    Ok(())
}

#[test]
fn dialog_enter_blocked_by_nested_popover_and_alert_dialog_opt_out() -> Result<()> {
    // Nested non-modal Popover above Dialog keeps Enter from firing the underlying Dialog button.
    let mut ui = Ui::new();
    let dialog_open = ui.context().signal(true);
    let pop_open = ui.context().signal(false);
    let confirms = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div().w(px(720.0)).h(px(520.0)).child(
            Dialog::new(dialog_open)
                .title("Outer")
                .body(move || {
                    Popover::new("Open Help", |_| div().child("Popover details"))
                        .title("Help")
                        .open(pop_open)
                })
                .footer(move || {
                    Button::new("Apply").variant("primary").on_press(move |cx| {
                        cx.update_in_place(confirms, |n| *n += 1)?;
                        cx.set(dialog_open, false)
                    })
                }),
        )
    }))?;

    accept(&mut ui, view, 720.0, 520.0)?;
    ui.context().set(pop_open, true)?;
    accept(&mut ui, view, 720.0, 520.0)?;
    ui.dispatch_key(view, &key_down(Key::Enter))?;
    accept(&mut ui, view, 720.0, 520.0)?;
    assert!(*ui.context().read(dialog_open)?);
    assert_eq!(*ui.context().read(confirms)?, 0);

    // Once Popover closes via Escape, Enter on outer dialog confirms normally.
    assert!(ui.dispatch_key(view, &key_down(Key::Named(NamedKey::Escape)))?);
    accept(&mut ui, view, 720.0, 520.0)?;
    assert!(!*ui.context().read(pop_open)?);
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 720.0, 520.0)?;
    assert!(!*ui.context().read(dialog_open)?);
    assert_eq!(*ui.context().read(confirms)?, 1);

    // AlertDialog confirms on Enter from TextInput by default, and supports confirm_on_enter(false).
    let mut alert_ui = Ui::new();
    let a_open = alert_ui.context().signal(true);
    let a_confirms = alert_ui.context().signal(0usize);
    let reason = alert_ui.context().signal(TextInputState::new("ok"));

    let alert_view = alert_ui.mount(component(move |_| {
        div().w(px(640.0)).h(px(480.0)).child(
            AlertDialog::new(a_open, "Confirm Action")
                .body(move || TextInput::new(reason).accessible_label("Reason"))
                .on_confirm(move |cx| cx.update_in_place(a_confirms, |n| *n += 1)),
        )
    }))?;

    accept(&mut alert_ui, alert_view, 640.0, 480.0)?;
    let reason_node = find_nodes_by_role(&alert_ui, alert_view, Role::TextInput)?[0];
    alert_ui.focus(alert_view, reason_node)?;
    accept(&mut alert_ui, alert_view, 640.0, 480.0)?;
    assert!(alert_ui.dispatch_key(alert_view, &key_down(Key::Enter))?);
    accept(&mut alert_ui, alert_view, 640.0, 480.0)?;
    assert!(!*alert_ui.context().read(a_open)?);
    assert_eq!(*alert_ui.context().read(a_confirms)?, 1);

    // Opting out with confirm_on_enter(false) leaves AlertDialog open when Enter is pressed in TextInput.
    let mut alert_oo_ui = Ui::new();
    let ao_open = alert_oo_ui.context().signal(true);
    let ao_confirms = alert_oo_ui.context().signal(0usize);
    let ao_reason = alert_oo_ui.context().signal(TextInputState::new("ok"));
    let alert_oo_view = alert_oo_ui.mount(component(move |_| {
        div().w(px(640.0)).h(px(480.0)).child(
            AlertDialog::new(ao_open, "Confirm Action")
                .confirm_on_enter(false)
                .body(move || TextInput::new(ao_reason).accessible_label("Reason"))
                .on_confirm(move |cx| cx.update_in_place(ao_confirms, |n| *n += 1)),
        )
    }))?;
    accept(&mut alert_oo_ui, alert_oo_view, 640.0, 480.0)?;
    let ao_reason_node = find_nodes_by_role(&alert_oo_ui, alert_oo_view, Role::TextInput)?[0];
    alert_oo_ui.focus(alert_oo_view, ao_reason_node)?;
    accept(&mut alert_oo_ui, alert_oo_view, 640.0, 480.0)?;
    alert_oo_ui.dispatch_key(alert_oo_view, &key_down(Key::Enter))?;
    accept(&mut alert_oo_ui, alert_oo_view, 640.0, 480.0)?;
    assert!(*alert_oo_ui.context().read(ao_open)?);
    assert_eq!(*alert_oo_ui.context().read(ao_confirms)?, 0);

    Ok(())
}

#[test]
fn app_auto_focus_prioritizes_inputs_and_buttons_inside_overlays() -> Result<()> {
    // 1. Dialog + TextInput::auto_focus(true): focuses input on open, allows immediate typing & Enter submit.
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let project = ui.context().signal(TextInputState::new("Solor"));
    let saves = ui.context().signal(0usize);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(700.0))
            .h(px(500.0))
            .child(Button::new("Edit").on_press(move |cx| cx.set(open, true)))
            .child(
                Dialog::new(open)
                    .title("Project Settings")
                    .body(move || {
                        TextInput::new(project)
                            .accessible_label("Project Name")
                            .auto_focus(true)
                    })
                    .footer(move || {
                        Button::new("Save").variant("primary").on_press(move |cx| {
                            cx.update_in_place(saves, |n| *n += 1)?;
                            cx.set(open, false)
                        })
                    }),
            )
    }))?;

    accept(&mut ui, view, 700.0, 500.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::Button)?[0];
    ui.focus(view, trigger)?;
    ui.context().set(open, true)?;
    accept(&mut ui, view, 700.0, 500.0)?;

    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];
    assert_eq!(ui.focused(view)?, Some(input_node));
    ui.dispatch_text_input(view, TextInputEvent::Commit(" UI".into()))?;
    accept(&mut ui, view, 700.0, 500.0)?;
    assert_eq!(ui.context().read(project)?.text(), "Solor UI");
    assert!(ui.dispatch_key(view, &key_down(Key::Enter))?);
    accept(&mut ui, view, 700.0, 500.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(*ui.context().read(saves)?, 1);

    // 2. Dialog + TextArea::auto_focus(true): focuses textarea instead of dialog surface.
    let mut area_ui = Ui::new();
    let area_open = area_ui.context().signal(true);
    let area_state = area_ui.context().signal(TextInputState::new("Notes"));
    let area_view = area_ui.mount(component(move |_| {
        div()
            .w(px(640.0))
            .h(px(480.0))
            .child(Dialog::new(area_open).title("Memo").body(move || {
                TextArea::new(area_state)
                    .accessible_label("Memo field")
                    .auto_focus(true)
            }))
    }))?;
    accept(&mut area_ui, area_view, 640.0, 480.0)?;
    let area_node = find_nodes_by_role(&area_ui, area_view, Role::TextInput)?[0];
    assert_eq!(area_ui.focused(area_view)?, Some(area_node));

    // 3. Dialog + explicit Button::auto_focus(true): focuses that footer button instead of dialog surface.
    let mut btn_ui = Ui::new();
    let btn_open = btn_ui.context().signal(true);
    let btn_view = btn_ui.mount(component(move |_| {
        div().w(px(640.0)).h(px(480.0)).child(
            Dialog::new(btn_open)
                .title("Actions")
                .footer(|| Button::new("Custom Focus").auto_focus(true)),
        )
    }))?;
    accept(&mut btn_ui, btn_view, 640.0, 480.0)?;
    let custom_btn = find_nodes_by_role(&btn_ui, btn_view, Role::Button)?
        .into_iter()
        .find(|&id| {
            btn_ui
                .semantic_tree(btn_view)
                .ok()
                .and_then(|t| t.get(id).and_then(|s| s.label.clone()))
                .as_deref()
                == Some("Custom Focus")
        })
        .expect("Custom Focus button");
    assert_eq!(btn_ui.focused(btn_view)?, Some(custom_btn));

    // 4. AlertDialog + TextInput::auto_focus(true) in body: body input keeps priority over footer button.
    let mut alert_ui = Ui::new();
    let a_open = alert_ui.context().signal(true);
    let a_reason = alert_ui.context().signal(TextInputState::new("reason"));
    let a_view = alert_ui.mount(component(move |_| {
        div().w(px(640.0)).h(px(480.0)).child(
            AlertDialog::new(a_open, "Delete")
                .destructive(true)
                .body(move || {
                    TextInput::new(a_reason)
                        .accessible_label("Reason")
                        .auto_focus(true)
                }),
        )
    }))?;
    accept(&mut alert_ui, a_view, 640.0, 480.0)?;
    let a_input = find_nodes_by_role(&alert_ui, a_view, Role::TextInput)?[0];
    assert_eq!(alert_ui.focused(a_view)?, Some(a_input));

    // 5. Popover + TextInput::auto_focus(true): focuses input inside popover instead of popover container.
    let mut pop_ui = Ui::new();
    let p_open = pop_ui.context().signal(true);
    let p_filter = pop_ui.context().signal(TextInputState::new(""));
    let p_view = pop_ui.mount(component(move |_| {
        div().w(px(640.0)).h(px(420.0)).child(
            Popover::new("Filter", move |_| {
                TextInput::new(p_filter)
                    .accessible_label("Filter query")
                    .auto_focus(true)
            })
            .title("Filter")
            .open(p_open),
        )
    }))?;
    accept(&mut pop_ui, p_view, 640.0, 420.0)?;
    let p_input = find_nodes_by_role(&pop_ui, p_view, Role::TextInput)?[0];
    assert_eq!(pop_ui.focused(p_view)?, Some(p_input));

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
fn dialog_and_popover_entrance_animations_advance_immediately_and_settle() -> Result<()> {
    // 1. Dialog entrance starts at partial opacity + offset on first paint and settles cleanly.
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(false);
        let view = ui.mount(component(move |_| {
            div().w(px(640.0)).h(px(480.0)).child(
                Dialog::new(open)
                    .title("Animated Dialog")
                    .transition_duration(Duration::from_millis(120))
                    .body(|| div().h(px(40.0)).child(text("Dialog content"))),
            )
        }))?;

        accept(&mut ui, view, 640.0, 480.0)?;
        ui.context().set(open, true)?;
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(640.0),
                height: px(480.0),
            },
        )?;

        let frame1 = ui.record_frame(view)?;
        assert!(frame1.requests_animation_frame());
        let (draws1, ptr1) = frame1.into_parts();
        ui.accept_pointer_frame(ptr1)?;

        let mut layers1 = Vec::new();
        collect_group_layers(&draws1, &mut layers1);
        assert!(
            layers1
                .iter()
                .any(|(t, a)| *a > 0 && *a < 255 && t.is_some_and(|m| m.ty > 0.0)),
            "expected Dialog entrance first frame to paint partial alpha with positive Y offset, got {layers1:?}"
        );

        std::thread::sleep(Duration::from_millis(140));
        ui.dispatch_frame(view, Duration::from_millis(140))?;
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(640.0),
                height: px(480.0),
            },
        )?;
        let frame2 = ui.record_frame(view)?;
        assert!(!frame2.requests_animation_frame());
        let (draws2, ptr2) = frame2.into_parts();
        ui.accept_pointer_frame(ptr2)?;

        let mut layers2 = Vec::new();
        collect_group_layers(&draws2, &mut layers2);
        assert!(
            !layers2.iter().any(|(_, a)| *a < 255),
            "settled Dialog should have full opacity, got {layers2:?}"
        );
    }

    // 2. Popover entrance animates immediately along placement direction and settles cleanly.
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(false);
        let view = ui.mount(component(move |_| {
            div()
                .w(px(640.0))
                .h(px(480.0))
                .flex()
                .items_center()
                .justify_center()
                .child(
                    Popover::custom(
                        |_| div().w(px(80.0)).h(px(32.0)),
                        |_| div().w(px(120.0)).h(px(40.0)),
                    )
                    .placement(OverlayPlacement::Below)
                    .transition_duration(Duration::from_millis(120))
                    .open(open),
                )
        }))?;

        accept(&mut ui, view, 640.0, 480.0)?;
        ui.context().set(open, true)?;
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(640.0),
                height: px(480.0),
            },
        )?;
        let frame1 = ui.record_frame(view)?;
        assert!(frame1.requests_animation_frame());
        let (draws1, ptr1) = frame1.into_parts();
        ui.accept_pointer_frame(ptr1)?;

        let mut layers1 = Vec::new();
        collect_group_layers(&draws1, &mut layers1);
        assert!(
            layers1
                .iter()
                .any(|(t, a)| *a > 0 && *a < 255 && t.is_some_and(|m| m.ty < 0.0)),
            "expected Popover Below entrance to slide downward from negative Y, got {layers1:?}"
        );

        std::thread::sleep(Duration::from_millis(140));
        ui.dispatch_frame(view, Duration::from_millis(140))?;
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(640.0),
                height: px(480.0),
            },
        )?;
        let frame2 = ui.record_frame(view)?;
        assert!(!frame2.requests_animation_frame());
    }

    // 3. Zero transition_duration disables entrance animation and emits no partial-alpha frames.
    {
        let mut ui = Ui::new();
        let open = ui.context().signal(true);
        let view = ui.mount(component(move |_| {
            div().w(px(640.0)).h(px(480.0)).child(
                Dialog::new(open)
                    .title("Instant Dialog")
                    .transition_duration(Duration::ZERO)
                    .body(|| div().h(px(20.0))),
            )
        }))?;

        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(640.0),
                height: px(480.0),
            },
        )?;
        let frame = ui.record_frame(view)?;
        assert!(!frame.requests_animation_frame());
    }

    Ok(())
}

#[test]
fn dialog_key_context_routes_scoped_bindings_and_isolates_background_shortcuts() -> Result<()> {
    struct DialogConfirm;
    struct BackgroundCmd;

    let ctrl = Modifiers {
        control: true,
        ..Default::default()
    };

    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let log = ui.context().signal(Vec::<&'static str>::new());
    ui.bind_keys([
        KeyBinding::new(Key::Enter.with(Modifier::Ctrl), DialogConfirm)
            .in_context(key_context::DIALOG),
        KeyBinding::new(Key::K.with(Modifier::Ctrl), BackgroundCmd),
    ]);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(640.0))
            .h(px(480.0))
            .on_action(move |_: &DialogConfirm, cx| {
                cx.update_in_place(log, |v| v.push("wrong-root-dialog-handler"))
            })
            .on_action(move |_: &BackgroundCmd, cx| {
                cx.update_in_place(log, |v| v.push("bg:action"))
            })
            .on_shortcut(Key::J.with(Modifier::Ctrl), move |cx| {
                cx.update_in_place(log, |v| v.push("bg:shortcut"))
            })
            .child(div().focusable())
            .child(
                Dialog::new(open)
                    .title("Confirm Action")
                    .transition_duration(Duration::ZERO)
                    .body(move || {
                        div()
                            .on_action(move |_: &DialogConfirm, cx| {
                                cx.update_in_place(log, |v| v.push("dialog:confirm"))
                            })
                            .child(Button::new("Focused Inside Dialog"))
                    }),
            )
    }))?;

    accept(&mut ui, view, 640.0, 480.0)?;
    let ctrl_enter = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::Named(NamedKey::Enter),
        modifiers: ctrl,
    };
    let ctrl_k = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::K,
        modifiers: ctrl,
    };
    let ctrl_j = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::J,
        modifiers: ctrl,
    };

    // Modal Dialog isolates background bindings/shortcuts and matches key_context::DIALOG.
    let dialog_btn = {
        let tree = ui.semantic_tree(view)?;
        find_nodes_by_role(&ui, view, Role::Button)?
            .into_iter()
            .find(|&id| {
                tree.get(id).and_then(|s| s.label.as_deref()) == Some("Focused Inside Dialog")
            })
            .expect("focused dialog body button")
    };
    ui.focus(view, dialog_btn)?;
    let _ = ui.dispatch_key(view, &ctrl_k)?;
    let _ = ui.dispatch_key(view, &ctrl_j)?;
    assert_eq!(ui.context().read(log)?.as_slice(), &[] as &[&str]);
    assert!(ui.dispatch_key(view, &ctrl_enter)?);
    assert_eq!(ui.context().read(log)?.as_slice(), &["dialog:confirm"]);

    // Closing dialog returns focus to background, where background bindings apply and Dialog-scoped binding does not.
    ui.context().set(open, false)?;
    accept(&mut ui, view, 640.0, 480.0)?;
    ui.focus_next(view)?;
    assert!(!ui.dispatch_key(view, &ctrl_enter)?);
    assert!(ui.dispatch_key(view, &ctrl_k)?);
    assert!(ui.dispatch_key(view, &ctrl_j)?);
    assert_eq!(
        ui.context().read(log)?.as_slice(),
        &["dialog:confirm", "bg:action", "bg:shortcut"]
    );

    Ok(())
}

#[test]
fn dialog_avoids_safe_area_and_lifts_above_ime() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(true);
    let insets = ui.context().signal(WindowInsets {
        safe_area: Edges {
            top: px(48.0),
            bottom: px(24.0),
            ..Edges::default()
        },
        ime: Edges::default(),
        consumed: Edges::default(),
    });

    let view = ui.mount(component(move |_| {
        provide_window_insets(
            insets,
            div().w(px(400.0)).h(px(800.0)).child(
                Dialog::new(open)
                    .title("Edit Profile")
                    .transition_duration(Duration::ZERO)
                    .body(|| div().h(px(400.0)).child(text("Tall form body")))
                    .footer(|| Button::new("Save").variant("primary")),
            ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 800.0)?;
    let node_rect = |ui: &Ui, id: NodeId| -> Result<SurfaceRect> {
        let tree = ui.semantic_tree(view)?;
        tree.get(id)
            .and_then(|n| n.bounds)
            .ok_or_else(|| anyhow::anyhow!("missing semantic bounds"))
    };
    let dlg = find_nodes_by_role(&ui, view, Role::Dialog)?[0];
    let resting = node_rect(&ui, dlg)?;

    // Open software keyboard (320px bottom IME): dialog must lift and shrink to stay above keyboard.
    ui.context().set(
        insets,
        WindowInsets {
            safe_area: Edges {
                top: px(48.0),
                bottom: px(24.0),
                ..Edges::default()
            },
            ime: Edges {
                bottom: px(320.0),
                ..Edges::default()
            },
            consumed: Edges::default(),
        },
    )?;
    accept(&mut ui, view, 400.0, 800.0)?;
    let lifted = node_rect(&ui, dlg)?;

    assert!(lifted.origin.y.get() >= 48.0 + 24.0 - 0.5);
    assert!(lifted.origin.y.get() + lifted.size.height.get() <= 800.0 - 320.0 - 24.0 + 0.5);
    assert!(lifted.origin.y.get() < resting.origin.y.get());

    Ok(())
}
