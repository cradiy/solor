//! Integration tests for [`Checkbox`], [`Switch`], and [`RadioGroup`] selection widgets.
use std::time::Duration;

use anyhow::Result;
use solor::{
    FocusHandle, NodeId, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::Size,
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::{Checked, Orientation, Role, SemanticAction},
};
use solor_widgets::{
    BuiltinIcon, Checkbox, CheckboxPart, ControlSize, IconSource, RadioGroup, RadioOption,
    RadioPart, ResolveContext, Switch, SwitchPart, ThemeRuntime, ThemeScope, ThemeStore, Token,
    WidgetIcons, WidgetStyled, default_styles, default_theme, provide_icons, provide_theme,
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

fn paint_subtree(ui: &Ui, view: ViewId, root: NodeId, draws: &mut Vec<solor::Draw>) -> Result<()> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        ui.paint(view, node, draws)?;
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(())
}

#[test]
fn checkbox_toggle_tri_state_keyboard_semantic_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let checked = ui.context().signal(false);
    let indeterminate = ui.context().signal(true);
    let disabled = ui.context().signal(false);
    let handle = FocusHandle::new();

    let view = ui.mount(component(move |_| {
        div().w(px(320.0)).h(px(120.0)).p(px(12.0)).child(
            Checkbox::new(checked)
                .indeterminate(indeterminate)
                .label("Select all")
                .focus_handle(handle)
                .disabled(disabled)
                .transition_duration(Duration::ZERO)
                .on_change(move |next, cx| {
                    cx.set(indeterminate, false)?;
                    cx.set(checked, next)
                }),
        )
    }))?;

    accept(&mut ui, view, 320.0, 120.0)?;
    let node = find_nodes_by_role(&ui, view, Role::CheckBox)?[0];

    // Initially mixed.
    assert_eq!(
        ui.semantic_tree(view)?.get(node).and_then(|s| s.checked),
        Some(Checked::Mixed)
    );

    // Click transitions Mixed -> Checked.
    let rect = view_rect(&ui, view, node)?;
    let cx = rect.origin.x.get() + 10.0;
    let cy = rect.origin.y.get() + rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, cx, cy), Primary))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(*ui.context().read(checked)?);
    assert!(!*ui.context().read(indeterminate)?);
    assert_eq!(
        ui.semantic_tree(view)?.get(node).and_then(|s| s.checked),
        Some(Checked::Checked)
    );

    // Space key activation toggles Checked -> Unchecked.
    ui.focus(view, node)?;
    accept(&mut ui, view, 320.0, 120.0)?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Up))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(!*ui.context().read(checked)?);
    assert_eq!(
        ui.semantic_tree(view)?.get(node).and_then(|s| s.checked),
        Some(Checked::Unchecked)
    );

    // Enter key toggles Unchecked -> Checked.
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(*ui.context().read(checked)?);

    // Semantic Click toggles Checked -> Unchecked.
    assert!(ui.dispatch_semantic_action(view, node, SemanticAction::Click)?);
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(!*ui.context().read(checked)?);

    // Disabled checkbox suppresses click, keyboard, and semantic activation.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 320.0, 120.0)?;
    ui.dispatch_pointer(view, Down(mouse_sample(2, cx, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, cx, cy), Primary))?;
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    assert!(!ui.dispatch_semantic_action(view, node, SemanticAction::Click)?);
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(!*ui.context().read(checked)?);

    Ok(())
}

#[test]
fn checkbox_hidden_label_and_configurable_icons() -> Result<()> {
    let mut ui = Ui::new();
    let state = ui.context().signal(Checked::Mixed);

    let view = ui.mount(component(move |_| {
        provide_icons(
            WidgetIcons::default()
                .check(IconSource::custom(|icon_cx, _cx| {
                    div()
                        .w(icon_cx.size.clone())
                        .h(icon_cx.size.clone())
                        .rounded(px(999.0))
                }))
                .indeterminate(BuiltinIcon::Minus),
            div().w(px(300.0)).h(px(100.0)).p(px(12.0)).child(
                Checkbox::new(state)
                    .label("Hidden visible label")
                    .label_visible(false)
                    .check_icon(BuiltinIcon::Check)
                    .on_change(move |next, cx| cx.set(state, Checked::from(next))),
            ),
        )
    }))?;

    accept(&mut ui, view, 300.0, 100.0)?;
    let cb = find_nodes_by_role(&ui, view, Role::CheckBox)?[0];
    let tree = ui.semantic_tree(view)?;
    let sem = tree.get(cb).expect("checkbox semantics");
    assert_eq!(sem.label.as_deref(), Some("Hidden visible label"));
    assert_eq!(sem.checked, Some(Checked::Mixed));

    // Visual children contain only the indicator box (no label text leaf).
    let cb_children: Vec<NodeId> = ui.children(view, cb)?.collect();
    assert_eq!(cb_children.len(), 1);

    // Paint passes cleanly in both Mixed and Checked states with configured icons.
    let mut draws = Vec::new();
    paint_subtree(&ui, view, cb, &mut draws)?;
    assert!(!draws.is_empty());

    ui.context().set(state, Checked::Checked)?;
    accept(&mut ui, view, 300.0, 100.0)?;
    draws.clear();
    paint_subtree(&ui, view, cb, &mut draws)?;
    assert!(!draws.is_empty());

    Ok(())
}

#[test]
fn switch_click_drag_keyboard_semantic_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let checked = ui.context().signal(false);
    let disabled = ui.context().signal(false);
    let changes = ui.context().signal(0_usize);
    let handle = FocusHandle::new();

    let view = ui.mount(component(move |_| {
        div().w(px(320.0)).h(px(120.0)).p(px(12.0)).child(
            Switch::new(checked)
                .label("Notifications")
                .checked_content(BuiltinIcon::Check)
                .unchecked_content("0")
                .focus_handle(handle)
                .disabled(disabled)
                .transition_duration(Duration::ZERO)
                .on_change(move |next, cx| {
                    cx.set(checked, next)?;
                    cx.update_in_place(changes, |count| *count += 1)
                }),
        )
    }))?;

    accept(&mut ui, view, 320.0, 120.0)?;
    let node = find_nodes_by_role(&ui, view, Role::Switch)?[0];
    let rect = view_rect(&ui, view, node)?;
    let start_x = rect.origin.x.get() + 10.0;
    let cy = rect.origin.y.get() + rect.size.height.get() * 0.5;

    assert_eq!(
        ui.semantic_tree(view)?.get(node).and_then(|s| s.checked),
        Some(Checked::Unchecked)
    );

    // Drag right past 50% commits `true`.
    ui.dispatch_pointer(view, Down(mouse_sample(1, start_x, cy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, start_x + 18.0, cy)))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, start_x + 18.0, cy), Primary))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(*ui.context().read(checked)?);
    assert_eq!(*ui.context().read(changes)?, 1);

    // Drag left past 50% then return right before releasing -> cancels without spurious toggle.
    ui.dispatch_pointer(view, Down(mouse_sample(2, start_x + 18.0, cy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(2, start_x + 4.0, cy)))?;
    ui.dispatch_pointer(view, Move(mouse_sample(2, start_x + 16.0, cy)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, start_x + 16.0, cy), Primary))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(*ui.context().read(checked)?);
    assert_eq!(*ui.context().read(changes)?, 1);

    // Click (no drag) toggles `true -> false`.
    ui.dispatch_pointer(view, Down(mouse_sample(3, start_x, cy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(3, start_x, cy), Primary))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(!*ui.context().read(checked)?);

    // Space & Enter toggle.
    ui.focus(view, node)?;
    accept(&mut ui, view, 320.0, 120.0)?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Up))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(*ui.context().read(checked)?);

    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(!*ui.context().read(checked)?);

    // Semantic click toggles.
    assert!(ui.dispatch_semantic_action(view, node, SemanticAction::Click)?);
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(*ui.context().read(checked)?);

    // Disabled switch suppresses drag, click, key, and semantic action.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 320.0, 120.0)?;
    let before = *ui.context().read(changes)?;
    ui.dispatch_pointer(view, Down(mouse_sample(4, start_x + 16.0, cy), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(4, start_x - 10.0, cy)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(4, start_x - 10.0, cy), Primary))?;
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    assert!(!ui.dispatch_semantic_action(view, node, SemanticAction::Click)?);
    accept(&mut ui, view, 320.0, 120.0)?;
    assert!(*ui.context().read(checked)?);
    assert_eq!(*ui.context().read(changes)?, before);

    Ok(())
}

#[test]
fn radio_group_roving_focus_arrows_home_end_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(None::<solor::SharedString>);
    let group_disabled = ui.context().signal(false);
    let first_enabled_handle = FocusHandle::new();

    let view = ui.mount(component(move |_| {
        div().w(px(360.0)).h(px(220.0)).p(px(12.0)).child(
            RadioGroup::new(
                [
                    RadioOption::new("locked", "Locked first").disabled(true),
                    RadioOption::new("alpha", "Alpha"),
                    RadioOption::new("skip", "Skipped middle").disabled(true),
                    RadioOption::new("beta", "Beta"),
                    RadioOption::new("gamma", "Gamma"),
                ],
                selected,
            )
            .accessible_label("Options")
            .option_focus_handle(1, first_enabled_handle)
            .disabled(group_disabled)
            .transition_duration(Duration::ZERO)
            .on_change(move |value, cx| cx.set(selected, Some(value))),
        )
    }))?;

    accept(&mut ui, view, 360.0, 220.0)?;
    let group_node = find_nodes_by_role(&ui, view, Role::Group)?[0];
    let radios = find_nodes_by_role(&ui, view, Role::Radio)?;
    assert_eq!(radios.len(), 5);
    assert_eq!(
        ui.semantic_tree(view)?
            .get(group_node)
            .map(|s| s.orientation),
        Some(Some(Orientation::Vertical))
    );

    // Tab enters the first enabled radio item (skipping index 0 which is disabled), without changing `selected` yet.
    ui.focus_next(view)?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.focused(view)?, Some(radios[1]));
    assert_eq!(*ui.context().read(selected)?, None);

    // ArrowDown moves to "beta" (skipping disabled index 2) and selects it.
    ui.dispatch_key(view, &key_event(Key::ArrowDown, KeyState::Down))?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.focused(view)?, Some(radios[3]));
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("beta"));
    assert_eq!(
        ui.semantic_tree(view)?
            .get(radios[3])
            .and_then(|s| s.checked),
        Some(Checked::Checked)
    );

    // End jumps to last enabled ("gamma"), ArrowRight wraps back to first enabled ("alpha").
    ui.dispatch_key(view, &key_event(Key::End, KeyState::Down))?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.focused(view)?, Some(radios[4]));
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("gamma"));

    ui.dispatch_key(view, &key_event(Key::ArrowRight, KeyState::Down))?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.focused(view)?, Some(radios[1]));
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("alpha"));

    // ArrowUp wraps to "gamma", Home jumps back to "alpha".
    ui.dispatch_key(view, &key_event(Key::ArrowUp, KeyState::Down))?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.focused(view)?, Some(radios[4]));
    ui.dispatch_key(view, &key_event(Key::Home, KeyState::Down))?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.focused(view)?, Some(radios[1]));

    // Single Tab stop: Tab out wraps back onto the same active item rather than visiting other group items.
    assert_eq!(ui.focus_next(view)?, Some(radios[1]));

    // Clicking disabled option does not select it.
    let disabled_rect = view_rect(&ui, view, radios[2])?;
    let dx = disabled_rect.origin.x.get() + 8.0;
    let dy = disabled_rect.origin.y.get() + disabled_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, dx, dy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, dx, dy), Primary))?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("alpha"));

    // Clicking enabled option selects it; disabling group blocks further changes.
    let beta_rect = view_rect(&ui, view, radios[3])?;
    let bx = beta_rect.origin.x.get() + 8.0;
    let by = beta_rect.origin.y.get() + beta_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(2, bx, by), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, bx, by), Primary))?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("beta"));

    ui.context().set(group_disabled, true)?;
    accept(&mut ui, view, 360.0, 220.0)?;
    assert!(!ui.dispatch_semantic_action(view, radios[4], SemanticAction::Click)?);
    accept(&mut ui, view, 360.0, 220.0)?;
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("beta"));

    Ok(())
}

#[test]
fn selection_recipes_validate_sizes_variants_and_theme_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    styles.validate(&theme)?;

    let light_ctx = ResolveContext::new(&theme, "light", "neutral")?;

    let cb = Checkbox::new(true)
        .variant("invalid")
        .part(CheckboxPart::Indicator, |s| s.rounded(px(4.0)))
        .part(CheckboxPart::Mark, |s| s.text_color(rgb(0xffffff)))
        .part(CheckboxPart::Label, |s| s.font_weight(500));
    cb.validate(&light_ctx, &styles)?;

    let bad_cb = Checkbox::new(false).variant("nonexistent");
    assert!(bad_cb.validate(&light_ctx, &styles).is_err());

    let sw = Switch::new(true)
        .variant("invalid")
        .part(SwitchPart::Thumb, |s| s.bg(rgb(0xffffff)))
        .part(SwitchPart::Label, |s| s.text_size(px(14.0)));
    sw.validate(&light_ctx, &styles)?;

    let bad_sw = Switch::new(false).bg(Token::<solor::Rgba>::new("missing"));
    assert!(bad_sw.validate(&light_ctx, &styles).is_err());

    let bad_scope_sw = Switch::new(false).scope(ThemeScope::with_style_set("missing"));
    assert!(bad_scope_sw.validate(&light_ctx, &styles).is_err());

    let rg = RadioGroup::new([RadioOption::new("a", "A")], "a")
        .variant("invalid")
        .part(RadioPart::Item, |s| s.gap(px(8.0)))
        .part(RadioPart::Indicator, |s| s.w(px(20.0)).h(px(20.0)))
        .part(RadioPart::Dot, |s| s.w(px(8.0)).h(px(8.0)))
        .part(RadioPart::Label, |s| s.font_weight(500));
    rg.validate(&light_ctx, &styles)?;

    // Horizontal layout and ControlSize presets produce expected layout differences.
    let mut ui = Ui::new();
    let view = ui.mount(component(|cx| {
        let store = ThemeStore::new(default_theme(), "light").expect("theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("runtime");
        runtime.set_mode(cx, "dark").expect("dark mode");

        provide_theme(
            runtime,
            div()
                .w(px(420.0))
                .h(px(240.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(Switch::new(true).size(ControlSize::Sm))
                .child(Switch::new(true).size(ControlSize::Lg))
                .child(
                    RadioGroup::new(
                        [RadioOption::new("x", "X"), RadioOption::new("y", "Y")],
                        "x",
                    )
                    .horizontal(true),
                ),
        )
    }))?;

    accept(&mut ui, view, 420.0, 240.0)?;
    let switches = find_nodes_by_role(&ui, view, Role::Switch)?;
    let sm_geom = ui.geometry(view, switches[0]).expect("sm switch geom");
    let lg_geom = ui.geometry(view, switches[1]).expect("lg switch geom");
    assert!(lg_geom.metrics.size.width > sm_geom.metrics.size.width);
    assert!(lg_geom.metrics.size.height > sm_geom.metrics.size.height);

    let group = find_nodes_by_role(&ui, view, Role::Group)?[0];
    assert_eq!(
        ui.semantic_tree(view)?.get(group).map(|s| s.orientation),
        Some(Some(Orientation::Horizontal))
    );
    let radios = find_nodes_by_role(&ui, view, Role::Radio)?;
    let r0 = view_rect(&ui, view, radios[0])?;
    let r1 = view_rect(&ui, view, radios[1])?;
    assert!(r1.origin.x > r0.origin.x);

    Ok(())
}
