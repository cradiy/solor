//! Integration tests for [`ColorPicker`], [`AlphaSlider`], and [`ColorPickerTrigger`].
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    Draw, IntoElement, NodeId, Rgba, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::Size,
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::{Role, SemanticAction, SemanticNodeId},
    style::Property,
};
use solor_widgets::{
    AlphaSlider, ColorPicker, ColorPickerEvent, ColorPickerPart, ColorPickerState,
    ColorPickerTrigger, ControlSize, Hsva, Popover, ResolveContext, ThemeRuntime, ThemeStore,
    WidgetStyled, default_styles, default_theme, format_hex_color, provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState, shift: bool) -> KeyEvent {
    let modifiers = Modifiers {
        shift,
        ..Default::default()
    };
    KeyEvent {
        state,
        repeat: false,
        key,
        modifiers,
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

fn find_node_by_role_and_label(ui: &Ui, view: ViewId, role: Role, label: &str) -> Result<NodeId> {
    let tree = ui.semantic_tree(view)?;
    find_nodes_by_role(ui, view, role)?
        .into_iter()
        .find(|&id| tree.get(id).and_then(|n| n.label.as_deref()) == Some(label))
        .ok_or_else(|| anyhow::anyhow!("missing node with role {role:?} and label {label:?}"))
}

fn view_rect(ui: &Ui, view: ViewId, target: NodeId) -> Result<SurfaceRect> {
    let mut stack = vec![(ui.root(view)?, px(0.0), px(0.0))];
    while let Some((node, ox, oy)) = stack.pop() {
        let geom = ui.geometry(view, node).expect("laid-out node geometry");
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

fn border_widths(ui: &mut Ui, view: ViewId, node: NodeId) -> Result<Vec<solor::Pixels>> {
    let mut draws = Vec::new();
    ui.paint(view, node, &mut draws)?;
    Ok(draws
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Border { paint, .. } => Some(paint.widths.top),
            _ => None,
        })
        .collect())
}

#[test]
fn color_picker_recipe_validates_variants_parts_and_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    let mut ui = Ui::new();
    let state = ColorPickerState::new(&mut ui.context(), rgb(0x3b82f6));

    for mode in ["light", "dark"] {
        let ctx = ResolveContext::new(&theme, mode, "neutral")?;

        for variant in ["default", "plain"] {
            let mut picker = ColorPicker::new(state).variant(variant);
            let mut alpha = AlphaSlider::new(state).variant(variant);
            let mut trigger = ColorPickerTrigger::from_state(state).variant(variant);

            for part in [
                ColorPickerPart::Area,
                ColorPickerPart::HueTrack,
                ColorPickerPart::Marker,
                ColorPickerPart::AlphaTrack,
                ColorPickerPart::Trigger,
                ColorPickerPart::Swatch,
            ] {
                picker = picker.part(part, |s| s.opacity(0.95));
                alpha = alpha.part(part, |s| s.opacity(0.95));
                trigger = trigger.part(part, |s| s.opacity(0.95));
            }

            picker.validate(&ctx, &styles)?;
            alpha.validate(&ctx, &styles)?;
            trigger.validate(&ctx, &styles)?;
        }

        let unknown_variant = ColorPicker::new(state).variant("nonexistent_variant");
        assert!(unknown_variant.validate(&ctx, &styles).is_err());

        let unknown_alpha = AlphaSlider::new(state).variant("nonexistent_variant");
        assert!(unknown_alpha.validate(&ctx, &styles).is_err());

        let unknown_trigger = ColorPickerTrigger::from_state(state).variant("nonexistent_variant");
        assert!(unknown_trigger.validate(&ctx, &styles).is_err());
    }

    Ok(())
}

#[test]
fn color_picker_sv_drag_and_keyboard_emit_preview_and_commit() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ColorPickerState::from_hsva(&mut ui.context(), Hsva::new(0.0, 1.0, 1.0, 1.0));
    let events: Rc<RefCell<Vec<ColorPickerEvent>>> = Rc::new(RefCell::new(Vec::new()));
    let previews = Rc::new(RefCell::new(0usize));
    let commits = Rc::new(RefCell::new(0usize));

    let view = ui.mount(component({
        let events = Rc::clone(&events);
        let previews = Rc::clone(&previews);
        let commits = Rc::clone(&commits);
        move |_| {
            provide_theme(
                runtime,
                div().p(px(16.0)).child(
                    ColorPicker::new(state)
                        .sv_accessible_label("SV Area")
                        .on_preview({
                            let previews = Rc::clone(&previews);
                            move |_, _| {
                                *previews.borrow_mut() += 1;
                                Ok(())
                            }
                        })
                        .on_commit({
                            let commits = Rc::clone(&commits);
                            move |_, _| {
                                *commits.borrow_mut() += 1;
                                Ok(())
                            }
                        })
                        .on_event({
                            let events = Rc::clone(&events);
                            move |ev, _| {
                                events.borrow_mut().push(ev);
                                Ok(())
                            }
                        }),
                ),
            )
        }
    }))?;

    accept(&mut ui, view, 420.0, 360.0)?;
    let sv_node = find_node_by_role_and_label(&ui, view, Role::Slider, "SV Area")?;
    let rect = view_rect(&ui, view, sv_node)?;
    let cx = rect.origin.x.get() + rect.size.width.get() * 0.5;
    let cy = rect.origin.y.get() + rect.size.height.get() * 0.5;

    ui.dispatch_pointer(view, Down(mouse_sample(1, cx, cy), Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    let mid = state.hsva(&ui.context())?;
    assert!(
        (mid.s - 0.5).abs() < 0.03,
        "expected s ~ 0.5, got {}",
        mid.s
    );
    assert!(
        (mid.v - 0.5).abs() < 0.03,
        "expected v ~ 0.5, got {}",
        mid.v
    );
    assert_eq!(*previews.borrow(), 1);
    assert_eq!(*commits.borrow(), 0);

    // Drag outside top-right bounds and release -> clamps to (s=1.0, v=1.0) and commits.
    let out_x = rect.origin.x.get() + rect.size.width.get() + 40.0;
    let out_y = rect.origin.y.get() - 30.0;
    ui.dispatch_pointer(view, Move(mouse_sample(1, out_x, out_y)))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    let clamped = state.hsva(&ui.context())?;
    assert_eq!(clamped.s, 1.0);
    assert_eq!(clamped.v, 1.0);
    assert_eq!(*commits.borrow(), 0);

    ui.dispatch_pointer(view, Up(mouse_sample(1, out_x, out_y), Primary))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    assert_eq!(*commits.borrow(), 1);
    assert!(matches!(
        events.borrow().first(),
        Some(ColorPickerEvent::Preview(_))
    ));
    assert!(matches!(
        events.borrow().last(),
        Some(ColorPickerEvent::Commit(_))
    ));
    // Pointer click/drag does not activate the keyboard focus-visible outline.
    assert!(!border_widths(&mut ui, view, sv_node)?.contains(&px(2.0)));

    // Blur and press Tab: keyboard navigation focuses SV and activates its 2px focus-visible outline.
    ui.blur(view)?;
    accept(&mut ui, view, 420.0, 360.0)?;
    ui.dispatch_key(
        view,
        &key_event(NamedKey::Tab.into(), KeyState::Down, false),
    )?;
    accept(&mut ui, view, 420.0, 360.0)?;
    assert_eq!(ui.focused(view)?, Some(sv_node));
    assert!(border_widths(&mut ui, view, sv_node)?.contains(&px(2.0)));

    // Keyboard stepping: ArrowLeft (-0.01 s), Shift+ArrowDown (-0.10 v).
    ui.focus(view, sv_node)?;
    accept(&mut ui, view, 420.0, 360.0)?;
    ui.dispatch_key(view, &key_event(Key::ArrowLeft, KeyState::Down, false))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    let after_left = state.hsva(&ui.context())?;
    assert!((after_left.s - 0.99).abs() < 1e-4, "got s={}", after_left.s);
    assert_eq!(*commits.borrow(), 2);

    ui.dispatch_key(view, &key_event(Key::ArrowDown, KeyState::Down, true))?;
    accept(&mut ui, view, 420.0, 360.0)?;
    let after_shift_down = state.hsva(&ui.context())?;
    assert!(
        (after_shift_down.v - 0.9).abs() < 1e-4,
        "got v={}",
        after_shift_down.v
    );
    assert_eq!(*commits.borrow(), 3);

    Ok(())
}

#[test]
fn color_picker_hue_vertical_horizontal_and_gray_preservation() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let v_state = ColorPickerState::from_hsva(&mut ui.context(), Hsva::new(0.0, 1.0, 1.0, 1.0));
    let h_state = ColorPickerState::from_hsva(&mut ui.context(), Hsva::new(0.0, 1.0, 1.0, 1.0));

    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div().flex().flex_col().gap(px(12.0)).p(px(16.0)).children([
                ColorPicker::new(v_state)
                    .hue_accessible_label("Vertical Hue")
                    .into_element(),
                ColorPicker::new(h_state)
                    .horizontal_hue(true)
                    .hue_accessible_label("Horizontal Hue")
                    .into_element(),
            ]),
        )
    }))?;

    accept(&mut ui, view, 420.0, 620.0)?;
    let v_hue = find_node_by_role_and_label(&ui, view, Role::Slider, "Vertical Hue")?;
    let v_rect = view_rect(&ui, view, v_hue)?;
    let vx = v_rect.origin.x.get() + v_rect.size.width.get() * 0.5;
    let vy = v_rect.origin.y.get() + v_rect.size.height.get() * 0.5;

    ui.dispatch_pointer(view, Down(mouse_sample(1, vx, vy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, vx, vy), Primary))?;
    accept(&mut ui, view, 420.0, 620.0)?;
    let vh = v_state.hsva(&ui.context())?.h;
    assert!(
        (vh - 0.5).abs() < 0.03,
        "expected vertical hue ~ 0.5, got {vh}"
    );

    // Horizontal hue drag: edges align 1:1 with thumb radius center, then click 75% travel.
    let h_hue = find_node_by_role_and_label(&ui, view, Role::Slider, "Horizontal Hue")?;
    let h_rect = view_rect(&ui, view, h_hue)?;
    let h_r = (h_rect.size.height.get() * 0.5).max(5.0);
    let hy = h_rect.origin.y.get() + h_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(
        view,
        Down(mouse_sample(2, h_rect.origin.x.get() + h_r, hy), Primary),
    )?;
    ui.dispatch_pointer(
        view,
        Up(mouse_sample(2, h_rect.origin.x.get() + h_r, hy), Primary),
    )?;
    accept(&mut ui, view, 420.0, 620.0)?;
    assert_eq!(h_state.hsva(&ui.context())?.h, 0.0);

    let hx_max = h_rect.origin.x.get() + h_rect.size.width.get() - h_r;
    ui.dispatch_pointer(view, Down(mouse_sample(2, hx_max, hy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, hx_max, hy), Primary))?;
    accept(&mut ui, view, 420.0, 620.0)?;
    assert_eq!(h_state.hsva(&ui.context())?.h, 1.0);

    let hx = h_rect.origin.x.get() + h_r + (h_rect.size.width.get() - 2.0 * h_r) * 0.75;
    ui.dispatch_pointer(view, Down(mouse_sample(2, hx, hy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, hx, hy), Primary))?;
    accept(&mut ui, view, 420.0, 620.0)?;
    let hh = h_state.hsva(&ui.context())?.h;
    assert!(
        (hh - 0.75).abs() < 1e-3,
        "expected horizontal hue ~ 0.75, got {hh}"
    );
    assert!(!border_widths(&mut ui, view, h_hue)?.contains(&px(2.0)));

    // Keyboard stepping: ArrowRight (+1 deg = +1/360), Shift+ArrowLeft (-10 deg = -10/360).
    ui.focus(view, h_hue)?;
    accept(&mut ui, view, 420.0, 620.0)?;
    ui.dispatch_key(view, &key_event(Key::ArrowRight, KeyState::Down, false))?;
    accept(&mut ui, view, 420.0, 620.0)?;
    let h_plus = h_state.hsva(&ui.context())?.h;
    assert!((h_plus - (hh + 1.0 / 360.0)).abs() < 1e-4);

    ui.dispatch_key(view, &key_event(Key::ArrowLeft, KeyState::Down, true))?;
    accept(&mut ui, view, 420.0, 620.0)?;
    let h_minus = h_state.hsva(&ui.context())?.h;
    assert!((h_minus - (h_plus - 10.0 / 360.0)).abs() < 1e-4);

    // Gray preservation: setting an achromatic gray keeps existing hue.
    let expected_hue = v_state.hsva(&ui.context())?.h;
    v_state.set_value(&mut ui.context(), rgb(0x808080))?;
    let gray_hsva = v_state.hsva(&ui.context())?;
    assert!((gray_hsva.h - expected_hue).abs() < 1e-6);
    assert_eq!(gray_hsva.s, 0.0);

    Ok(())
}

#[test]
fn alpha_slider_drag_keyboard_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let active_state =
        ColorPickerState::from_hsva(&mut ui.context(), Hsva::new(0.5, 1.0, 1.0, 1.0));
    let disabled_state =
        ColorPickerState::from_hsva(&mut ui.context(), Hsva::new(0.5, 1.0, 1.0, 0.6));
    let events: Rc<RefCell<Vec<ColorPickerEvent>>> = Rc::new(RefCell::new(Vec::new()));

    let view = ui.mount(component({
        let events = Rc::clone(&events);
        move |_| {
            provide_theme(
                runtime,
                div().flex().flex_col().gap(px(12.0)).p(px(16.0)).children([
                    div()
                        .w(px(280.0))
                        .child(
                            AlphaSlider::new(active_state)
                                .accessible_label("Active Alpha")
                                .on_event({
                                    let events = Rc::clone(&events);
                                    move |ev, _| {
                                        events.borrow_mut().push(ev);
                                        Ok(())
                                    }
                                }),
                        )
                        .into_element(),
                    div()
                        .w(px(280.0))
                        .child(
                            AlphaSlider::new(disabled_state)
                                .accessible_label("Disabled Alpha")
                                .disabled(true),
                        )
                        .into_element(),
                ]),
            )
        }
    }))?;

    accept(&mut ui, view, 360.0, 200.0)?;
    let active_node = find_node_by_role_and_label(&ui, view, Role::Slider, "Active Alpha")?;
    let rect = view_rect(&ui, view, active_node)?;
    let y = rect.origin.y.get() + rect.size.height.get() * 0.5;
    let x_quarter = rect.origin.x.get() + rect.size.width.get() * 0.25;

    ui.dispatch_pointer(view, Down(mouse_sample(1, x_quarter, y), Primary))?;
    accept(&mut ui, view, 360.0, 200.0)?;
    let preview_a = active_state.hsva(&ui.context())?.a;
    assert!((preview_a - 0.25).abs() < 0.03, "got alpha={preview_a}");
    assert!(matches!(
        events.borrow().last(),
        Some(ColorPickerEvent::Preview(_))
    ));

    let beyond_right = rect.origin.x.get() + rect.size.width.get() + 50.0;
    let thumb_r = (rect.size.height.get() * 0.5).max(5.0);
    ui.dispatch_pointer(
        view,
        Move(mouse_sample(1, rect.origin.x.get() + thumb_r, y)),
    )?;
    accept(&mut ui, view, 360.0, 200.0)?;
    assert_eq!(active_state.hsva(&ui.context())?.a, 0.0);

    ui.dispatch_pointer(view, Move(mouse_sample(1, beyond_right, y)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, beyond_right, y), Primary))?;
    accept(&mut ui, view, 360.0, 200.0)?;
    assert_eq!(active_state.hsva(&ui.context())?.a, 1.0);
    assert!(!border_widths(&mut ui, view, active_node)?.contains(&px(2.0)));
    assert!(matches!(
        events.borrow().last(),
        Some(ColorPickerEvent::Commit(_))
    ));

    // Keyboard stepping: ArrowLeft (-0.01), Shift+ArrowLeft (-0.10).
    ui.focus(view, active_node)?;
    accept(&mut ui, view, 360.0, 200.0)?;
    ui.dispatch_key(view, &key_event(Key::ArrowLeft, KeyState::Down, false))?;
    accept(&mut ui, view, 360.0, 200.0)?;
    assert!((active_state.hsva(&ui.context())?.a - 0.99).abs() < 1e-4);

    ui.dispatch_key(view, &key_event(Key::ArrowLeft, KeyState::Down, true))?;
    accept(&mut ui, view, 360.0, 200.0)?;
    assert!((active_state.hsva(&ui.context())?.a - 0.89).abs() < 1e-4);

    // Disabled AlphaSlider ignores pointer & keyboard input.
    let disabled_node = find_node_by_role_and_label(&ui, view, Role::Slider, "Disabled Alpha")?;
    let d_rect = view_rect(&ui, view, disabled_node)?;
    let dx = d_rect.origin.x.get() + d_rect.size.width.get() * 0.1;
    let dy = d_rect.origin.y.get() + d_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(2, dx, dy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, dx, dy), Primary))?;
    accept(&mut ui, view, 360.0, 200.0)?;
    assert!((disabled_state.hsva(&ui.context())?.a - 0.6).abs() < 1e-6);

    Ok(())
}

#[test]
fn color_picker_trigger_popover_sizes_and_labels() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ColorPickerState::new(&mut ui.context(), Rgba::new(0x3b, 0x82, 0xf6, 0xff));

    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div().flex().flex_col().gap(px(12.0)).p(px(16.0)).children([
                ColorPickerTrigger::from_state(state)
                    .size(ControlSize::Sm)
                    .accessible_label("Trigger Sm")
                    .on_press(|_| Ok(()))
                    .into_element(),
                Popover::custom(
                    move |trigger| {
                        ColorPickerTrigger::from_state(state)
                            .size(ControlSize::Md)
                            .show_value(true)
                            .accessible_label("Trigger Popover")
                            .active(Property::from_signal(trigger.open(), |&v| v))
                            .on_press(move |cx| trigger.toggle(cx))
                    },
                    move |_| ColorPicker::new(state).sv_accessible_label("Popover SV"),
                )
                .into_element(),
                ColorPickerTrigger::from_state(state)
                    .size(ControlSize::Lg)
                    .accessible_label("Trigger Lg")
                    .on_press(|_| Ok(()))
                    .into_element(),
            ]),
        )
    }))?;

    accept(&mut ui, view, 480.0, 520.0)?;
    let sm = find_node_by_role_and_label(&ui, view, Role::Button, "Trigger Sm")?;
    let md = find_node_by_role_and_label(&ui, view, Role::Button, "Trigger Popover")?;
    let lg = find_node_by_role_and_label(&ui, view, Role::Button, "Trigger Lg")?;

    assert!((view_rect(&ui, view, sm)?.size.height.get() - 28.0).abs() < 0.5);
    assert!((view_rect(&ui, view, md)?.size.height.get() - 36.0).abs() < 0.5);
    assert!((view_rect(&ui, view, lg)?.size.height.get() - 44.0).abs() < 0.5);

    // Popover SV area is absent until trigger is pressed.
    assert!(find_node_by_role_and_label(&ui, view, Role::Slider, "Popover SV").is_err());

    assert!(ui.dispatch_semantic_action(view, md, SemanticAction::Click)?);
    accept(&mut ui, view, 480.0, 520.0)?;
    assert!(find_node_by_role_and_label(&ui, view, Role::Slider, "Popover SV").is_ok());

    // State update reflects in trigger label format (#RRGGBB -> #RRGGBBAA when translucent).
    let opaque: Rgba = Rgba::new(0x3b, 0x82, 0xf6, 0xff);
    assert_eq!(format_hex_color(opaque), SharedString::from("#3B82F6"));
    state.set_value(&mut ui.context(), Rgba::new(0x10, 0xb9, 0x81, 0x80))?;
    assert_eq!(
        format_hex_color(state.value(&ui.context())?),
        SharedString::from("#10B98180")
    );

    // Pressing trigger again closes popover.
    assert!(ui.dispatch_semantic_action(view, md, SemanticAction::Click)?);
    accept(&mut ui, view, 480.0, 520.0)?;
    assert!(find_node_by_role_and_label(&ui, view, Role::Slider, "Popover SV").is_err());

    Ok(())
}

#[test]
fn shared_state_supports_multiple_concurrent_pickers_and_popover() -> Result<()> {
    let mut ui = Ui::new();
    let store = ThemeStore::new(default_theme(), "light")?;
    let runtime = ThemeRuntime::new(&mut ui.context(), store, "neutral")?;
    let state = ColorPickerState::new(&mut ui.context(), rgb(0x10b981));

    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div().flex().flex_col().gap(px(12.0)).p(px(16.0)).children([
                ColorPicker::new(state)
                    .size(ControlSize::Sm)
                    .horizontal_hue(true)
                    .show_alpha(true)
                    .sv_accessible_label("Inline SV")
                    .into_element(),
                AlphaSlider::new(state)
                    .accessible_label("External Alpha")
                    .into_element(),
                Popover::custom(
                    move |trigger| {
                        ColorPickerTrigger::from_state(state)
                            .show_value(true)
                            .accessible_label("Shared Popover Trigger")
                            .active(Property::from_signal(trigger.open(), |&v| v))
                            .on_press(move |cx| trigger.toggle(cx))
                    },
                    move |_| {
                        ColorPicker::new(state)
                            .show_alpha(true)
                            .sv_accessible_label("Popover Shared SV")
                    },
                )
                .into_element(),
            ]),
        )
    }))?;

    accept(&mut ui, view, 640.0, 720.0)?;
    let _frame0 = ui.record_frame(view)?;

    let trigger = find_node_by_role_and_label(&ui, view, Role::Button, "Shared Popover Trigger")?;
    assert!(ui.dispatch_semantic_action(view, trigger, SemanticAction::Click)?);
    accept(&mut ui, view, 640.0, 720.0)?;
    let _frame_open = ui.record_frame(view)?;

    assert!(find_node_by_role_and_label(&ui, view, Role::Slider, "Inline SV").is_ok());
    assert!(find_node_by_role_and_label(&ui, view, Role::Slider, "Popover Shared SV").is_ok());

    state.set_value(&mut ui.context(), Rgba::new(0xf4, 0x3f, 0x5e, 0xc0))?;
    accept(&mut ui, view, 640.0, 720.0)?;
    let _frame_updated = ui.record_frame(view)?;

    Ok(())
}
