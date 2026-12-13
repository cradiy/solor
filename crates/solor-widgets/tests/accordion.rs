//! Integration tests for [`Disclosure`] and [`Accordion`] widgets.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, NodeId, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::Size,
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::{Role, SemanticAction, SemanticNodeId},
    text::{TextInputEvent, TextInputState},
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Accordion, AccordionItem, AccordionMode, BuiltinIcon, ChevronPlacement, ControlSize,
    Disclosure, TextInput, WidgetThemeRuntime, provide_widget_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState) -> KeyEvent {
    KeyEvent {
        state,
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
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == role
        {
            out.push(node);
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

fn view_rect(ui: &Ui, view: ViewId, target: NodeId) -> Result<SurfaceRect> {
    let mut stack = vec![(ui.root(view)?, px(0.0), px(0.0))];
    while let Some((node, ox, oy)) = stack.pop() {
        let Some(geom) = ui.geometry(view, node) else {
            continue;
        };
        let abs_x = ox + geom.origin.x;
        let abs_y = oy + geom.origin.y;
        if node == target {
            return Ok(SurfaceRect {
                origin: solor::layout::Origin { x: abs_x, y: abs_y },
                size: geom.metrics.size,
            });
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        for child in children.into_iter().rev() {
            stack.push((child, abs_x, abs_y));
        }
    }
    anyhow::bail!("node {target:?} not found in view tree")
}

fn click_node(ui: &mut Ui, view: ViewId, node: NodeId, width: f32, height: f32) -> Result<()> {
    let rect = view_rect(ui, view, node)?;
    let x = rect.origin.x.get() + rect.size.width.get() * 0.5;
    let y = rect.origin.y.get() + rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, x, y), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, x, y), Primary))?;
    accept(ui, view, width, height)
}

fn has_rotated_group(draws: &[Draw]) -> bool {
    draws.iter().any(|draw| match draw {
        Draw::Group {
            transform, draws, ..
        } => {
            let rotated = transform
                .as_ref()
                .is_some_and(|m| m.b.abs() > 0.1 || m.c.abs() > 0.1);
            rotated || has_rotated_group(draws)
        }
        _ => false,
    })
}

#[test]
fn disclosure_and_accordion_variants_and_modes_render_cleanly() -> Result<()> {
    let mut ui = Ui::new();
    let runtime_sig = ui.context().signal(None::<WidgetThemeRuntime>);

    let view = ui.mount(component(move |cx| {
        let rt = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        let _ = cx.set(runtime_sig, Some(rt));

        provide_widget_theme(
            rt,
            div()
                .w(px(520.0))
                .h(px(640.0))
                .p(px(16.0))
                .gap(px(12.0))
                .flex()
                .flex_col()
                .child(
                    Disclosure::new("Small Ghost", div().child("Detail"))
                        .variant("ghost")
                        .size(ControlSize::Sm),
                )
                .child(
                    Disclosure::new("Large Card", div().child("Detail"))
                        .variant("card")
                        .size(ControlSize::Lg)
                        .default_open(true),
                )
                .child(
                    Accordion::new([
                        AccordionItem::new("a", "Bordered Item", div().child("Panel A")),
                        AccordionItem::new("b", "Second Item", div().child("Panel B")),
                    ])
                    .variant("bordered")
                    .size(ControlSize::Sm),
                )
                .child(
                    Accordion::new([AccordionItem::new("c", "Card Item", div().child("Panel C"))])
                        .variant("card")
                        .size(ControlSize::Lg),
                ),
        )
    }))?;

    accept(&mut ui, view, 520.0, 640.0)?;
    let light_frame = ui.record_frame(view)?;
    assert!(!light_frame.draws().is_empty());

    let rt = ui.context().read(runtime_sig)?.unwrap();
    rt.set(&mut ui.context(), NeutralTheme::dark())?;
    accept(&mut ui, view, 520.0, 640.0)?;
    let dark_frame = ui.record_frame(view)?;
    assert!(!dark_frame.draws().is_empty());

    Ok(())
}

#[test]
fn disclosure_toggle_controlled_disabled_semantics_and_chevron_rotation() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let disabled = ui.context().signal(false);
    let events = ui.context().signal(Vec::<bool>::new());

    let view = ui.mount(component(move |_| {
        div().w(px(420.0)).h(px(260.0)).p(px(16.0)).child(
            Disclosure::new(
                "Advanced Options",
                div().h(px(60.0)).child("Custom build flags"),
            )
            .open(open)
            .disabled(disabled)
            .icon(BuiltinIcon::Search)
            .chevron_placement(ChevronPlacement::Leading)
            .transition_duration(Duration::ZERO)
            .on_open_change(move |next, cx| cx.update_in_place(events, |log| log.push(next))),
        )
    }))?;

    accept(&mut ui, view, 420.0, 260.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::Button)?[0];
    assert!(find_nodes_by_role(&ui, view, Role::Region)?.is_empty());
    assert_eq!(
        ui.semantic_tree(view)?
            .get(trigger)
            .and_then(|s| s.expanded),
        Some(false)
    );

    // Closed initially -> chevron is unrotated.
    assert!(!has_rotated_group(ui.record_frame(view)?.draws()));

    // Clicking trigger opens panel, exposes Region semantics, and rotates leading chevron 90 degrees clockwise.
    click_node(&mut ui, view, trigger, 420.0, 260.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(ui.context().read(events)?.as_slice(), &[true]);
    let regions = find_nodes_by_role(&ui, view, Role::Region)?;
    assert_eq!(regions.len(), 1);
    let region = regions[0];
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.get(trigger).and_then(|s| s.expanded), Some(true));
    assert_eq!(
        tree.get(trigger).map(|s| s.controls.as_slice()),
        Some(&[SemanticNodeId::Element(region)][..])
    );
    assert_eq!(
        tree.get(region).map(|s| s.labelled_by.as_slice()),
        Some(&[SemanticNodeId::Element(trigger)][..])
    );
    assert!(has_rotated_group(ui.record_frame(view)?.draws()));
    assert!(view_rect(&ui, view, region)?.size.height.get() >= 60.0);

    // Semantic Collapse / Expand / Click actions update controlled signal and callback.
    assert!(ui.dispatch_semantic_action(view, trigger, SemanticAction::Collapse)?);
    accept(&mut ui, view, 420.0, 260.0)?;
    assert!(!*ui.context().read(open)?);
    assert_eq!(ui.context().read(events)?.as_slice(), &[true, false]);

    assert!(ui.dispatch_semantic_action(view, trigger, SemanticAction::Expand)?);
    accept(&mut ui, view, 420.0, 260.0)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(ui.context().read(events)?.as_slice(), &[true, false, true]);

    // Disabling prevents pointer, keyboard, and semantic toggles.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 420.0, 260.0)?;
    click_node(&mut ui, view, trigger, 420.0, 260.0)?;
    assert!(!ui.dispatch_semantic_action(view, trigger, SemanticAction::Collapse)?);
    ui.flush()?;
    assert!(*ui.context().read(open)?);
    assert_eq!(ui.context().read(events)?.as_slice(), &[true, false, true]);

    Ok(())
}

#[test]
fn accordion_single_mode_collapsible_and_non_collapsible_rules() -> Result<()> {
    let mut ui = Ui::new();
    let collapsible_val = ui.context().signal(Vec::<SharedString>::new());
    let locked_val = ui.context().signal(Vec::<SharedString>::new());

    let view = ui.mount(component(move |_| {
        div()
            .w(px(460.0))
            .h(px(520.0))
            .p(px(16.0))
            .gap(px(16.0))
            .flex()
            .flex_col()
            .child(
                Accordion::new([
                    AccordionItem::new(
                        "general",
                        "General",
                        div().h(px(40.0)).child("General body"),
                    ),
                    AccordionItem::new(
                        "network",
                        "Network",
                        div().h(px(40.0)).child("Network body"),
                    ),
                ])
                .mode(AccordionMode::Single)
                .collapsible(true)
                .default_expanded(["general"])
                .transition_duration(Duration::ZERO)
                .on_change(move |vals, cx| cx.set(collapsible_val, vals.to_vec())),
            )
            .child(
                Accordion::new([
                    AccordionItem::new("alpha", "Alpha", div().h(px(40.0)).child("Alpha body")),
                    AccordionItem::new("beta", "Beta", div().h(px(40.0)).child("Beta body")),
                ])
                .mode(AccordionMode::Single)
                .collapsible(false)
                .transition_duration(Duration::ZERO)
                .on_change(move |vals, cx| cx.set(locked_val, vals.to_vec())),
            )
    }))?;

    accept(&mut ui, view, 460.0, 520.0)?;
    let buttons = find_nodes_by_role(&ui, view, Role::Button)?;
    assert_eq!(buttons.len(), 4);

    // Non-collapsible accordion starts with first enabled item ("alpha") automatically open.
    let tree = ui.semantic_tree(view)?;
    assert_eq!(tree.get(buttons[0]).and_then(|s| s.expanded), Some(true));
    assert_eq!(tree.get(buttons[1]).and_then(|s| s.expanded), Some(false));
    assert_eq!(tree.get(buttons[2]).and_then(|s| s.expanded), Some(true));
    assert_eq!(tree.get(buttons[3]).and_then(|s| s.expanded), Some(false));

    // Collapsible accordion switches to second item and allows collapsing back to empty.
    click_node(&mut ui, view, buttons[1], 460.0, 520.0)?;
    assert_eq!(
        ui.context().read(collapsible_val)?.as_slice(),
        &[SharedString::from("network")]
    );
    click_node(&mut ui, view, buttons[1], 460.0, 520.0)?;
    assert!(ui.context().read(collapsible_val)?.is_empty());

    // Non-collapsible accordion refuses to close active item via click or semantic Collapse.
    click_node(&mut ui, view, buttons[2], 460.0, 520.0)?;
    assert_eq!(
        ui.semantic_tree(view)?
            .get(buttons[2])
            .and_then(|s| s.expanded),
        Some(true)
    );
    assert!(ui.dispatch_semantic_action(view, buttons[2], SemanticAction::Collapse)?);
    accept(&mut ui, view, 460.0, 520.0)?;
    assert_eq!(
        ui.semantic_tree(view)?
            .get(buttons[2])
            .and_then(|s| s.expanded),
        Some(true)
    );

    // Switching to "beta" moves single active section to "beta", then cannot collapse "beta".
    click_node(&mut ui, view, buttons[3], 460.0, 520.0)?;
    assert_eq!(
        ui.context().read(locked_val)?.as_slice(),
        &[SharedString::from("beta")]
    );
    click_node(&mut ui, view, buttons[3], 460.0, 520.0)?;
    assert_eq!(
        ui.semantic_tree(view)?
            .get(buttons[3])
            .and_then(|s| s.expanded),
        Some(true)
    );

    Ok(())
}

#[test]
fn accordion_multiple_mode_roving_keyboard_and_disabled_skip() -> Result<()> {
    let mut ui = Ui::new();
    let expanded = ui.context().signal(vec![SharedString::from("one")]);
    let changes = ui.context().signal(0_usize);

    let view = ui.mount(component(move |_| {
        div().w(px(440.0)).h(px(360.0)).p(px(16.0)).child(
            Accordion::new([
                AccordionItem::new("one", "First Section", div().child("One body"))
                    .subtitle("Summary line"),
                AccordionItem::new("two", "Disabled Section", div().child("Two body"))
                    .disabled(true),
                AccordionItem::new("three", "Third Section", div().child("Three body")),
            ])
            .mode(AccordionMode::Multiple)
            .expanded_values(expanded)
            .accessible_label("Settings Sections")
            .transition_duration(Duration::ZERO)
            .on_change(move |_, cx| cx.update_in_place(changes, |c| *c += 1)),
        )
    }))?;

    accept(&mut ui, view, 440.0, 360.0)?;
    let group = find_nodes_by_role(&ui, view, Role::Group)?[0];
    assert_eq!(
        ui.semantic_tree(view)?
            .get(group)
            .and_then(|s| s.label.as_deref()),
        Some("Settings Sections")
    );

    let triggers = find_nodes_by_role(&ui, view, Role::Button)?;
    assert_eq!(triggers.len(), 3);

    // Tab focuses the active item (index 0).
    ui.focus_next(view)?;
    accept(&mut ui, view, 440.0, 360.0)?;
    assert_eq!(ui.focused(view)?, Some(triggers[0]));

    // ArrowDown skips disabled index 1 and focuses index 2 without changing expansion.
    ui.dispatch_key(view, &key_event(Key::ArrowDown, KeyState::Down))?;
    accept(&mut ui, view, 440.0, 360.0)?;
    assert_eq!(ui.focused(view)?, Some(triggers[2]));
    assert_eq!(
        ui.context().read(expanded)?.as_slice(),
        &[SharedString::from("one")]
    );

    // Space toggles index 2 open while keeping "one" open.
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Up))?;
    accept(&mut ui, view, 440.0, 360.0)?;
    assert_eq!(
        ui.context().read(expanded)?.as_slice(),
        &[SharedString::from("one"), SharedString::from("three")]
    );
    assert_eq!(*ui.context().read(changes)?, 1);

    // Home returns focus to index 0; Enter collapses "one" leaving "three" open.
    ui.dispatch_key(view, &key_event(Key::Home, KeyState::Down))?;
    accept(&mut ui, view, 440.0, 360.0)?;
    assert_eq!(ui.focused(view)?, Some(triggers[0]));
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    accept(&mut ui, view, 440.0, 360.0)?;
    assert_eq!(
        ui.context().read(expanded)?.as_slice(),
        &[SharedString::from("three")]
    );

    Ok(())
}

#[test]
fn accordion_retains_mounted_content_state_across_collapse() -> Result<()> {
    let mut ui = Ui::new();
    let input_state = ui.context().signal(TextInputState::new("hello"));

    let view = ui.mount(component(move |_| {
        div().w(px(440.0)).h(px(280.0)).p(px(16.0)).child(
            Accordion::new([AccordionItem::new(
                "notes",
                "Notes",
                TextInput::new(input_state).accessible_label("Note field"),
            )])
            .default_expanded(["notes"])
            .transition_duration(Duration::ZERO),
        )
    }))?;

    accept(&mut ui, view, 440.0, 280.0)?;
    let trigger = find_nodes_by_role(&ui, view, Role::Button)?[0];
    let region = find_nodes_by_role(&ui, view, Role::Region)?[0];
    let input_node = find_nodes_by_role(&ui, view, Role::TextInput)?[0];

    ui.focus(view, input_node)?;
    accept(&mut ui, view, 440.0, 280.0)?;
    ui.dispatch_text_input(view, TextInputEvent::Commit(" world".into()))?;
    accept(&mut ui, view, 440.0, 280.0)?;
    assert_eq!(ui.context().read(input_state)?.text(), "hello world");

    // Collapse section: region hides via Display::None while input state stays mounted.
    click_node(&mut ui, view, trigger, 440.0, 280.0)?;
    assert!(ui.geometry(view, region).is_none());
    assert!(find_nodes_by_role(&ui, view, Role::Region)?.is_empty());

    // Re-expand section and confirm edited text persisted untouched.
    click_node(&mut ui, view, trigger, 440.0, 280.0)?;
    assert!(view_rect(&ui, view, region)?.size.height.get() > 20.0);
    assert_eq!(ui.context().read(input_state)?.text(), "hello world");

    Ok(())
}

#[test]
fn accordion_and_disclosure_explicit_divider_and_trigger_bottom_radius() -> Result<()> {
    fn collect_fills(draws: &[Draw], out: &mut Vec<[f32; 4]>) {
        for draw in draws {
            match draw {
                Draw::Fill { corner_radii, .. } => {
                    out.push([
                        corner_radii.top_left.get(),
                        corner_radii.top_right.get(),
                        corner_radii.bottom_right.get(),
                        corner_radii.bottom_left.get(),
                    ]);
                }
                Draw::Group { draws, .. } => collect_fills(draws, out),
                _ => {}
            }
        }
    }

    fn collect_bottom_borders(draws: &[Draw], out: &mut Vec<f32>) {
        for draw in draws {
            match draw {
                Draw::Border { paint, .. } if paint.widths.bottom.get() > 0.0 => {
                    out.push(paint.widths.bottom.get());
                }
                Draw::Group { draws, .. } => collect_bottom_borders(draws, out),
                _ => {}
            }
        }
    }

    // 1. Open Disclosure with flatten_trigger_bottom_when_open = false keeps rounded bottom corners
    // even when border_width > 0 and bg is opaque.
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div().w(px(360.0)).h(px(260.0)).child(
            Disclosure::new("Custom", div().child("Body"))
                .default_open(true)
                .style_with(|s, _| {
                    s.root_radius = px(12.0);
                    s.root_border_width = px(1.0);
                    s.trigger_radius = px(12.0);
                    s.trigger_bg = solor::Fill::Solid(solor::rgb(0x224466));
                    s.flatten_trigger_bottom_when_open = false;
                }),
        )
    }))?;
    accept(&mut ui, view, 360.0, 260.0)?;
    let mut disc_draws = Vec::new();
    let root = ui.root(view)?;
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        ui.paint(view, node, &mut disc_draws)?;
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    let mut disc_radii = Vec::new();
    collect_fills(&disc_draws, &mut disc_radii);
    assert!(
        disc_radii
            .iter()
            .any(|r| r.iter().all(|&v| (v - 12.0).abs() < 0.01)),
        "open Disclosure with flatten_trigger_bottom_when_open=false must preserve bottom corners: {disc_radii:?}"
    );

    // 2. Custom Accordion respects hide_last_divider explicitly regardless of variant name,
    // and "card" variant preserves its full 4-sided border including bottom.
    let mut acc_ui = Ui::new();
    let acc_view = acc_ui.mount(component(|cx| {
        let rt = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        provide_widget_theme(
            rt,
            div()
                .w(px(360.0))
                .h(px(400.0))
                .flex()
                .flex_col()
                .gap(px(16.0))
                .child(
                    Accordion::new([
                        AccordionItem::new("a", "A", div().child("One")),
                        AccordionItem::new("b", "B", div().child("Two")),
                    ])
                    .style_with(|s| {
                        s.hide_last_divider = true;
                    }),
                )
                .child(
                    Accordion::new([AccordionItem::new("c", "C", div().child("Card"))])
                        .variant("card"),
                ),
        )
    }))?;
    accept(&mut acc_ui, acc_view, 360.0, 400.0)?;
    let groups = find_nodes_by_role(&acc_ui, acc_view, Role::Group)?;
    assert_eq!(groups.len(), 2);

    let mut plain_draws = Vec::new();
    let mut stack = vec![groups[0]];
    while let Some(node) = stack.pop() {
        acc_ui.paint(acc_view, node, &mut plain_draws)?;
        let children: Vec<NodeId> = acc_ui.children(acc_view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    let mut plain_bottoms = Vec::new();
    collect_bottom_borders(&plain_draws, &mut plain_bottoms);
    assert_eq!(
        plain_bottoms.len(),
        1,
        "hide_last_divider=true should leave only 1 divider between 2 items: {plain_bottoms:?}"
    );

    let mut card_draws = Vec::new();
    let mut stack = vec![groups[1]];
    while let Some(node) = stack.pop() {
        acc_ui.paint(acc_view, node, &mut card_draws)?;
        let children: Vec<NodeId> = acc_ui.children(acc_view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    let mut card_bottoms = Vec::new();
    collect_bottom_borders(&card_draws, &mut card_bottoms);
    assert_eq!(
        card_bottoms.len(),
        1,
        "\"card\" accordion item must preserve its full border including bottom edge: {card_bottoms:?}"
    );

    Ok(())
}
