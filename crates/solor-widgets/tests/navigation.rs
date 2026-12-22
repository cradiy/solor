//! Integration tests for [`Segmented`] and [`Tabs`] widgets.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, NodeId, SharedString, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::{Edges, Size},
    platform::{SurfaceRect, WindowInsets},
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::{Checked, Role, SemanticAction},
    style::BoxShadow,
    text::TextInputState,
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    AppBar, BuiltinIcon, ControlSize, NavigationBar, NavigationBarItem, Segment, Segmented,
    SegmentedSpec, SegmentedStyle, Tab, Tabs, TabsSpec, TextInput, ThemeMode, WidgetTheme,
    WidgetThemeRuntime, provide_widget_theme, provide_window_insets,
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
    KeyEvent::new(key, state)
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

#[test]
fn segmented_click_roving_arrows_home_end_icon_only_and_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(None::<SharedString>);
    let group_disabled = ui.context().signal(false);

    let view = ui.mount(component(move |_| {
        div().w(px(420.0)).h(px(120.0)).p(px(12.0)).child(
            Segmented::new(
                [
                    Segment::new("locked", "Locked").disabled(true),
                    Segment::new("day", "Day"),
                    Segment::new("skip", "Skip").disabled(true),
                    Segment::new("week", "Week").icon_only(BuiltinIcon::Check),
                ],
                selected,
            )
            .accessible_label("View switcher")
            .disabled(group_disabled)
            .transition_duration(Duration::ZERO)
            .on_change(move |value, cx| cx.set(selected, Some(value))),
        )
    }))?;

    accept(&mut ui, view, 420.0, 120.0)?;
    let group = find_nodes_by_role(&ui, view, Role::Group)?[0];
    let items = find_nodes_by_role(&ui, view, Role::Radio)?;
    assert_eq!(items.len(), 4);

    // Equal widths across segments.
    let w0 = view_rect(&ui, view, items[0])?.size.width.get();
    let w1 = view_rect(&ui, view, items[1])?.size.width.get();
    let w3 = view_rect(&ui, view, items[3])?.size.width.get();
    assert!((w0 - w1).abs() < 0.5 && (w1 - w3).abs() < 0.5);

    // `icon_only` segment keeps accessible label while omitting visible text child (only icon child).
    assert_eq!(
        ui.semantic_tree(view)?
            .get(items[3])
            .and_then(|s| s.label.as_deref()),
        Some("Week")
    );
    let icon_only_children: Vec<NodeId> = ui.children(view, items[3])?.collect();
    assert_eq!(icon_only_children.len(), 1);

    // Single Tab stop enters first enabled segment (index 1: "day").
    ui.focus_next(view)?;
    accept(&mut ui, view, 420.0, 120.0)?;
    assert_eq!(ui.focused(view)?, Some(items[1]));

    // ArrowRight skips disabled index 2 -> lands on "week" (index 3) and selects it.
    ui.dispatch_key(view, &key_event(Key::ArrowRight, KeyState::Down))?;
    accept(&mut ui, view, 420.0, 120.0)?;
    assert_eq!(ui.focused(view)?, Some(items[3]));
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("week"));
    assert_eq!(
        ui.semantic_tree(view)?
            .get(items[3])
            .and_then(|s| s.checked),
        Some(Checked::Checked)
    );

    // ArrowLeft wraps/skips disabled index 2 back to "day" (index 1).
    ui.dispatch_key(view, &key_event(Key::ArrowLeft, KeyState::Down))?;
    accept(&mut ui, view, 420.0, 120.0)?;
    assert_eq!(ui.focused(view)?, Some(items[1]));
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("day"));

    // End -> "week", Home -> "day".
    ui.dispatch_key(view, &key_event(Key::End, KeyState::Down))?;
    accept(&mut ui, view, 420.0, 120.0)?;
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("week"));
    ui.dispatch_key(view, &key_event(Key::Home, KeyState::Down))?;
    accept(&mut ui, view, 420.0, 120.0)?;
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("day"));

    // Clicking "week" selects it and pill indicator paints cleanly.
    let week_rect = view_rect(&ui, view, items[3])?;
    let wx = week_rect.origin.x.get() + week_rect.size.width.get() * 0.5;
    let wy = week_rect.origin.y.get() + week_rect.size.height.get() * 0.5;
    ui.dispatch_pointer(view, Down(mouse_sample(1, wx, wy), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, wx, wy), Primary))?;
    accept(&mut ui, view, 420.0, 120.0)?;
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("week"));

    let mut draws = Vec::new();
    ui.paint(view, group, &mut draws)?;
    assert!(draws.len() >= 2);

    // Disabling group blocks pointer & semantic actions.
    ui.context().set(group_disabled, true)?;
    accept(&mut ui, view, 420.0, 120.0)?;
    assert!(!ui.dispatch_semantic_action(view, items[1], SemanticAction::Click)?);
    accept(&mut ui, view, 420.0, 120.0)?;
    assert_eq!(ui.context().read(selected)?.as_deref(), Some("week"));

    Ok(())
}

#[test]
fn tabs_automatic_activation_panels_semantics_and_state_preservation() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(SharedString::from("first"));
    let field_state = ui.context().signal(TextInputState::new("hello"));

    let view = ui.mount(component(move |_| {
        div().w(px(460.0)).h(px(260.0)).p(px(12.0)).child(
            Tabs::new(
                [
                    Tab::new("first", "First")
                        .icon(BuiltinIcon::Check)
                        .panel(TextInput::new(field_state)),
                    Tab::new("disabled", "Disabled").disabled(true).panel(div()),
                    Tab::new("second", "Second").panel(div().h(px(40.0))),
                ],
                selected,
            )
            .accessible_label("Main tabs")
            .transition_duration(Duration::ZERO)
            .on_change(move |value, cx| cx.set(selected, value)),
        )
    }))?;

    accept(&mut ui, view, 460.0, 260.0)?;
    let tab_lists = find_nodes_by_role(&ui, view, Role::TabList)?;
    let tabs = find_nodes_by_role(&ui, view, Role::Tab)?;
    let panels = find_nodes_by_role(&ui, view, Role::TabPanel)?;
    assert_eq!(tab_lists.len(), 1);
    assert_eq!(tabs.len(), 3);
    // Inactive panels (`Display::None`) are pruned from the semantic tree while staying mounted.
    assert_eq!(panels.len(), 1);

    // Verify `controls` and `labelled_by` semantic wiring + initial visibility.
    let tree = ui.semantic_tree(view)?;
    let first_tab_sem = tree.get(tabs[0]).expect("first tab");
    let first_panel_sem = tree.get(panels[0]).expect("first panel");
    assert_eq!(first_tab_sem.selected, Some(true));
    assert_eq!(first_tab_sem.controls, Some(first_panel_sem.id));
    assert_eq!(first_panel_sem.labelled_by, Some(first_tab_sem.id));
    assert!(view_rect(&ui, view, panels[0])?.size.height.get() > 0.0);

    // Mutate input inside first panel, then switch to "second" via ArrowRight (skipping disabled middle tab).
    ui.context()
        .update_in_place(field_state, |s| s.commit(" world"))?;
    ui.focus_next(view)?;
    accept(&mut ui, view, 460.0, 260.0)?;
    assert_eq!(ui.focused(view)?, Some(tabs[0]));

    ui.dispatch_key(view, &key_event(Key::ArrowRight, KeyState::Down))?;
    accept(&mut ui, view, 460.0, 260.0)?;
    assert_eq!(ui.focused(view)?, Some(tabs[2]));
    assert_eq!(ui.context().read(selected)?.as_ref(), "second");

    let second_panels = find_nodes_by_role(&ui, view, Role::TabPanel)?;
    assert_eq!(second_panels.len(), 1);
    let tree = ui.semantic_tree(view)?;
    let second_tab_sem = tree.get(tabs[2]).expect("second tab");
    let second_panel_sem = tree.get(second_panels[0]).expect("second panel");
    assert_eq!(second_tab_sem.controls, Some(second_panel_sem.id));
    assert_eq!(second_panel_sem.labelled_by, Some(second_tab_sem.id));
    assert!(view_rect(&ui, view, second_panels[0])?.size.height.get() > 0.0);

    // Switch back to "first" via Home: retained TextInput state is preserved.
    ui.dispatch_key(view, &key_event(Key::Home, KeyState::Down))?;
    accept(&mut ui, view, 460.0, 260.0)?;
    assert_eq!(ui.context().read(selected)?.as_ref(), "first");
    let back_panels = find_nodes_by_role(&ui, view, Role::TabPanel)?;
    assert_eq!(back_panels.len(), 1);
    assert_eq!(back_panels[0], panels[0]);
    assert_eq!(ui.context().read(field_state)?.text(), "hello world");

    Ok(())
}

#[test]
fn tabs_manual_activation_moves_focus_without_selecting_until_enter_or_space() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(SharedString::from("a"));
    let changes = ui.context().signal(0_usize);

    let view = ui.mount(component(move |_| {
        div().w(px(420.0)).h(px(180.0)).p(px(12.0)).child(
            Tabs::new(
                [
                    Tab::new("a", "Alpha").panel(div().h(px(24.0))),
                    Tab::new("b", "Beta").panel(div().h(px(24.0))),
                    Tab::new("c", "Gamma").panel(div().h(px(24.0))),
                ],
                selected,
            )
            .manual_activation(true)
            .transition_duration(Duration::ZERO)
            .on_change(move |value, cx| {
                cx.set(selected, value)?;
                cx.update_in_place(changes, |n| *n += 1)
            }),
        )
    }))?;

    accept(&mut ui, view, 420.0, 180.0)?;
    let tabs = find_nodes_by_role(&ui, view, Role::Tab)?;

    // Focus tab 0, press ArrowRight -> moves focus to tab 1 WITHOUT changing `selected`.
    ui.focus_next(view)?;
    accept(&mut ui, view, 420.0, 180.0)?;
    assert_eq!(ui.focused(view)?, Some(tabs[0]));

    ui.dispatch_key(view, &key_event(Key::ArrowRight, KeyState::Down))?;
    accept(&mut ui, view, 420.0, 180.0)?;
    assert_eq!(ui.focused(view)?, Some(tabs[1]));
    assert_eq!(ui.context().read(selected)?.as_ref(), "a");
    assert_eq!(*ui.context().read(changes)?, 0);

    // Space activates the focused tab ("b").
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Up))?;
    accept(&mut ui, view, 420.0, 180.0)?;
    assert_eq!(ui.context().read(selected)?.as_ref(), "b");
    assert_eq!(*ui.context().read(changes)?, 1);

    // ArrowRight moves focus to "c" without selecting, then Enter activates "c".
    ui.dispatch_key(view, &key_event(Key::ArrowRight, KeyState::Down))?;
    accept(&mut ui, view, 420.0, 180.0)?;
    assert_eq!(ui.focused(view)?, Some(tabs[2]));
    assert_eq!(ui.context().read(selected)?.as_ref(), "b");

    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    accept(&mut ui, view, 420.0, 180.0)?;
    assert_eq!(ui.context().read(selected)?.as_ref(), "c");
    assert_eq!(*ui.context().read(changes)?, 2);

    Ok(())
}

#[test]
fn navigation_recipes_validate_parts_sizes_and_modes() -> Result<()> {
    for theme in [NeutralTheme::light(), NeutralTheme::dark()] {
        let seg_style = theme.segmented_style(
            SegmentedSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            false,
        );
        assert!(seg_style.radius.get() > 0.0);
        let tabs_style = theme.tabs_style(TabsSpec {
            variant: None,
            size: ControlSize::Md,
        });
        assert!(tabs_style.panel_padding.get() > 0.0);
    }

    let _seg = Segmented::new([Segment::new("a", "A")], "a")
        .style_with(|s| s.indicator_radius = px(12.0))
        .item_style_with(|s, _| {
            s.font_weight = 600;
            s.icon_size = px(16.0);
        });

    let _tabs = Tabs::new([Tab::new("a", "A")], "a")
        .style_with(|s| {
            s.list_gap = px(8.0);
            s.panel_padding = px(20.0);
        })
        .item_style_with(|s, _| {
            s.height = px(40.0).into();
            s.indicator_height = px(3.0);
            s.icon_size = px(14.0);
        });

    let mut ui = Ui::new();
    let view = ui.mount(component(|cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        runtime.set(cx, NeutralTheme::dark()).expect("dark mode");

        provide_widget_theme(
            runtime,
            div()
                .w(px(440.0))
                .h(px(280.0))
                .flex()
                .flex_col()
                .gap(px(12.0))
                .child(
                    Segmented::new([Segment::new("1", "1"), Segment::new("2", "2")], "1")
                        .size(ControlSize::Sm),
                )
                .child(
                    Segmented::new([Segment::new("1", "1"), Segment::new("2", "2")], "1")
                        .size(ControlSize::Lg),
                )
                .child(Tabs::new([Tab::new("t1", "T1")], "t1").size(ControlSize::Sm))
                .child(Tabs::new([Tab::new("t1", "T1")], "t1").size(ControlSize::Lg)),
        )
    }))?;

    accept(&mut ui, view, 440.0, 280.0)?;
    let groups = find_nodes_by_role(&ui, view, Role::Group)?;
    let seg_sm = view_rect(&ui, view, groups[0])?;
    let seg_lg = view_rect(&ui, view, groups[1])?;
    assert!(seg_lg.size.height > seg_sm.size.height);

    let tab_nodes = find_nodes_by_role(&ui, view, Role::Tab)?;
    let tab_sm = view_rect(&ui, view, tab_nodes[0])?;
    let tab_lg = view_rect(&ui, view, tab_nodes[1])?;
    assert!(tab_lg.size.height > tab_sm.size.height);

    Ok(())
}

fn paint_subtree(ui: &Ui, view: ViewId, root: NodeId, draws: &mut Vec<Draw>) -> Result<()> {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        ui.paint(view, node, draws)?;
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(())
}

fn collect_shadows(draws: &[Draw], out: &mut Vec<BoxShadow<solor::Pixels>>) {
    for draw in draws {
        match draw {
            Draw::Shadow { shadow, .. } => out.push(*shadow),
            Draw::Group { draws, .. } => collect_shadows(draws, out),
            _ => {}
        }
    }
}

#[test]
fn segmented_indicator_paints_theme_aware_shadows_and_clears_when_disabled() -> Result<()> {
    struct ShadowSegmentedTheme(ThemeMode);
    impl WidgetTheme for ShadowSegmentedTheme {
        fn mode(&self) -> ThemeMode {
            self.0
        }
        fn segmented_style(&self, spec: SegmentedSpec<'_>, disabled: bool) -> SegmentedStyle {
            let mut style = SegmentedStyle::unstyled(spec, disabled);
            style.indicator_lens_backdrop = None;
            if !disabled {
                let alpha = if self.0.is_dark() { 96 } else { 36 };
                style.indicator_shadows = std::rc::Rc::from([BoxShadow::new(
                    px(0.0),
                    px(1.0),
                    solor::Rgba::new(0, 0, 0, alpha),
                )
                .blur(px(2.0))]);
            }
            style
        }
    }

    let mut ui = Ui::new();
    let disabled = ui.context().signal(false);
    let runtime_sig = ui.context().signal(None::<WidgetThemeRuntime>);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, ShadowSegmentedTheme(ThemeMode::Light));
        let _ = cx.set(runtime_sig, Some(runtime));

        provide_widget_theme(
            runtime,
            div().w(px(360.0)).h(px(100.0)).p(px(12.0)).child(
                Segmented::new([Segment::new("a", "One"), Segment::new("b", "Two")], "a")
                    .disabled(disabled)
                    .transition_duration(Duration::ZERO),
            ),
        )
    }))?;

    accept(&mut ui, view, 360.0, 100.0)?;
    let group = find_nodes_by_role(&ui, view, Role::Group)?[0];

    let mut light_draws = Vec::new();
    paint_subtree(&ui, view, group, &mut light_draws)?;
    let mut light_shadows = Vec::new();
    collect_shadows(&light_draws, &mut light_shadows);
    assert!(
        !light_shadows.is_empty(),
        "enabled segmented indicator should paint shadows in light mode"
    );

    let runtime = ui.context().read(runtime_sig)?.expect("runtime");
    {
        let mut cx = ui.context();
        runtime.set(&mut cx, ShadowSegmentedTheme(ThemeMode::Dark))?;
    }
    accept(&mut ui, view, 360.0, 100.0)?;
    let mut dark_draws = Vec::new();
    paint_subtree(&ui, view, group, &mut dark_draws)?;
    let mut dark_shadows = Vec::new();
    collect_shadows(&dark_draws, &mut dark_shadows);
    assert_eq!(dark_shadows.len(), light_shadows.len());
    assert!(dark_shadows[0].color.alpha > light_shadows[0].color.alpha);

    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 360.0, 100.0)?;
    let mut disabled_draws = Vec::new();
    paint_subtree(&ui, view, group, &mut disabled_draws)?;
    let mut disabled_shadows = Vec::new();
    collect_shadows(&disabled_draws, &mut disabled_shadows);
    assert!(
        disabled_shadows.is_empty(),
        "disabled segmented indicator should not paint shadows"
    );

    Ok(())
}

#[test]
fn segmented_divided_items_clamp_inner_hover_corners_to_dividers() -> Result<()> {
    use solor::{Fill, Rgba};

    let hover_color = Rgba::new(20, 30, 40, 24);
    let mut ui = Ui::new();
    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        provide_widget_theme(
            runtime,
            div().w(px(360.0)).h(px(100.0)).p(px(12.0)).child(
                Segmented::new(
                    [
                        Segment::new("day", "Day"),
                        Segment::new("week", "Week"),
                        Segment::new("month", "Month"),
                    ],
                    "day",
                )
                .style_with(|s| {
                    s.padding_x = px(0.0);
                    s.padding_y = px(0.0);
                    s.border_width = px(1.0);
                    s.border_color = rgb(0x888888);
                    s.divider_width = px(1.0);
                })
                .item_style_with(move |s, st| {
                    let left = if st.is_first { px(999.0) } else { px(0.0) };
                    let right = if st.is_last { px(999.0) } else { px(0.0) };
                    s.radius = solor::style::Corners {
                        top_left: left,
                        top_right: right,
                        bottom_right: right,
                        bottom_left: left,
                    };
                    if st.hovered {
                        s.bg = hover_color;
                    }
                })
                .transition_duration(Duration::ZERO),
            ),
        )
    }))?;

    accept(&mut ui, view, 360.0, 100.0)?;
    let radios = find_nodes_by_role(&ui, view, Role::Radio)?;
    assert_eq!(radios.len(), 3);

    let hover_radii_of =
        |ui: &mut Ui, index: usize| -> Result<solor::style::Corners<solor::Pixels>> {
            let r = view_rect(ui, view, radios[index])?;
            let cx_pt = r.origin.x.get() + r.size.width.get() * 0.5;
            let cy_pt = r.origin.y.get() + r.size.height.get() * 0.5;
            ui.dispatch_pointer(view, Move(mouse_sample(1, cx_pt, cy_pt)))?;
            accept(ui, view, 360.0, 100.0)?;
            let mut draws = Vec::new();
            ui.paint(view, radios[index], &mut draws)?;
            draws
                .into_iter()
                .find_map(|d| match d {
                    Draw::Fill {
                        fill: Fill::Solid(c),
                        corner_radii,
                        ..
                    } if c == hover_color => Some(corner_radii),
                    _ => None,
                })
                .ok_or_else(|| anyhow::anyhow!("missing hover fill on segment {index}"))
        };

    // First item ("Day"): rounded outer left corners, flush 0px inner right corners.
    let first = hover_radii_of(&mut ui, 0)?;
    assert!(first.top_left.get() > 10.0 && first.bottom_left.get() > 10.0);
    assert_eq!(first.top_right, px(0.0));
    assert_eq!(first.bottom_right, px(0.0));

    // Middle item ("Week"): flush 0px on all four corners between the two dividers.
    let middle = hover_radii_of(&mut ui, 1)?;
    assert_eq!(middle.top_left, px(0.0));
    assert_eq!(middle.top_right, px(0.0));
    assert_eq!(middle.bottom_right, px(0.0));
    assert_eq!(middle.bottom_left, px(0.0));

    // Last item ("Month"): flush 0px inner left corners, rounded outer right corners.
    let last = hover_radii_of(&mut ui, 2)?;
    assert_eq!(last.top_left, px(0.0));
    assert_eq!(last.bottom_left, px(0.0));
    assert!(last.top_right.get() > 10.0 && last.bottom_right.get() > 10.0);

    Ok(())
}

#[test]
fn app_bar_and_navigation_bar_apply_safe_area_only_when_opted_in() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal("home");
    let insets = ui.context().signal(WindowInsets {
        safe_area: Edges {
            top: px(44.0),
            right: px(8.0),
            bottom: px(24.0),
            left: px(8.0),
        },
        ime: Edges {
            bottom: px(300.0),
            ..Edges::default()
        },
        consumed: Edges::default(),
    });

    let view = ui.mount(component(move |_| {
        provide_window_insets(
            insets,
            div()
                .w(px(400.0))
                .h(px(600.0))
                .flex()
                .flex_col()
                .items_stretch()
                .child(
                    div()
                        .role(Role::Region)
                        .label("InlineBar")
                        .child(AppBar::new("Inline")),
                )
                .child(
                    div()
                        .role(Role::Region)
                        .label("EdgeBar")
                        .child(AppBar::new("Edge").safe_area(true)),
                )
                .child(
                    div()
                        .role(Role::Region)
                        .label("InlineNav")
                        .child(NavigationBar::new(
                            selected,
                            [NavigationBarItem::new("home", "Home")],
                        )),
                )
                .child(
                    div().role(Role::Region).label("EdgeNav").child(
                        NavigationBar::new(selected, [NavigationBarItem::new("home", "Home")])
                            .safe_area(true),
                    ),
                ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 600.0)?;
    let tree = ui.semantic_tree(view)?;
    let find_by_label = |role: Role, want: &str| -> Result<SurfaceRect> {
        let id = find_nodes_by_role(&ui, view, role)?
            .into_iter()
            .find(|&id| tree.get(id).and_then(|s| s.label.as_deref()) == Some(want))
            .ok_or_else(|| anyhow::anyhow!("missing node {want}"))?;
        view_rect(&ui, view, id)
    };

    let inline_bar = find_by_label(Role::Region, "InlineBar")?;
    let edge_bar = find_by_label(Role::Region, "EdgeBar")?;
    assert!((edge_bar.size.height.get() - inline_bar.size.height.get() - 44.0).abs() < 1.0);

    let inline_nav = find_by_label(Role::Region, "InlineNav")?;
    let edge_nav = find_by_label(Role::Region, "EdgeNav")?;
    // NavigationBar safe area uses safe_area.bottom (24px), not ime.bottom (300px).
    assert!((edge_nav.size.height.get() - inline_nav.size.height.get() - 24.0).abs() < 1.0);

    Ok(())
}

#[test]
fn tabs_sliding_indicator_works_without_list_backdrop() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(SharedString::from("first"));
    let indicator_fill = rgb(0x336699);

    let view = ui.mount(component(move |_| {
        div().w(px(320.0)).h(px(120.0)).child(
            Tabs::new(
                [Tab::new("first", "Alpha"), Tab::new("second", "Beta")],
                selected,
            )
            .style_with(move |s| {
                s.list_backdrop = None;
                s.sliding_indicator = true;
                s.indicator_bg = solor::Fill::Solid(indicator_fill);
                s.indicator_radius = px(8.0);
                s.list_padding_x = px(4.0);
                s.list_padding_y = px(4.0);
            }),
        )
    }))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    // Frame 0 populates child tab bounds during paint; frame 1 paints the measured indicator pill.
    let f0 = ui.record_frame(view)?;
    ui.accept_pointer_frame(f0.into_pointer_frame())?;
    ui.dispatch_frame(view, Duration::from_millis(16))?;
    accept(&mut ui, view, 320.0, 120.0)?;
    let tablist = find_nodes_by_role(&ui, view, Role::TabList)?[0];
    let mut draws = Vec::new();
    paint_subtree(&ui, view, tablist, &mut draws)?;

    fn has_fill(draws: &[Draw], target: solor::Rgba) -> bool {
        draws.iter().any(|d| match d {
            Draw::Fill { fill, .. } => *fill == solor::Fill::Solid(target),
            Draw::Group { draws, .. } => has_fill(draws, target),
            _ => false,
        })
    }
    assert!(
        has_fill(&draws, indicator_fill),
        "sliding_indicator=true must render its indicator pill even with list_backdrop=None"
    );

    Ok(())
}

#[test]
fn segmented_labels_update_reactively_in_place() -> Result<()> {
    let mut ui = Ui::new();
    let lang = ui.context().signal("en");
    let selected = ui.context().signal(SharedString::from("light"));

    let view = ui.mount(component(move |_| {
        let light_label = solor::style::Property::from_signal(lang, |&l| {
            SharedString::from(if l == "zh" { "浅色" } else { "Light" })
        });
        let dark_label = solor::style::Property::from_signal(lang, |&l| {
            SharedString::from(if l == "zh" { "深色" } else { "Dark" })
        });
        div().w(px(260.0)).h(px(80.0)).child(Segmented::new(
            [
                Segment::new("light", light_label),
                Segment::new("dark", dark_label),
            ],
            selected,
        ))
    }))?;

    accept(&mut ui, view, 260.0, 80.0)?;
    let radios_before = find_nodes_by_role(&ui, view, Role::Radio)?;
    assert_eq!(radios_before.len(), 2);
    let sem_en = ui.semantic_tree(view)?;
    let labels_en: Vec<Option<&str>> = radios_before
        .iter()
        .map(|id| sem_en.get(*id).and_then(|n| n.label.as_deref()))
        .collect();
    assert_eq!(labels_en, vec![Some("Light"), Some("Dark")]);

    {
        let mut cx = ui.context();
        cx.set(lang, "zh")?;
    }
    accept(&mut ui, view, 260.0, 80.0)?;
    let radios_after = find_nodes_by_role(&ui, view, Role::Radio)?;
    assert_eq!(radios_before, radios_after);

    let sem_zh = ui.semantic_tree(view)?;
    let labels_zh: Vec<Option<&str>> = radios_after
        .iter()
        .map(|id| sem_zh.get(*id).and_then(|n| n.label.as_deref()))
        .collect();
    assert_eq!(labels_zh, vec![Some("浅色"), Some("深色")]);

    let frame_zh = ui.record_frame(view)?;
    let mut rendered = Vec::new();
    fn collect_text(draws: &[Draw], out: &mut Vec<String>) {
        for d in draws {
            match d {
                Draw::Text { paragraph, .. } => out.push(paragraph.text.to_string()),
                Draw::Group { draws, .. } => collect_text(draws, out),
                Draw::LayerPair { inputs, .. } => {
                    collect_text(&inputs[0], out);
                    collect_text(&inputs[1], out);
                }
                _ => {}
            }
        }
    }
    collect_text(frame_zh.draws(), &mut rendered);
    assert!(rendered.iter().any(|t| t == "浅色"));
    assert!(rendered.iter().any(|t| t == "深色"));
    Ok(())
}
