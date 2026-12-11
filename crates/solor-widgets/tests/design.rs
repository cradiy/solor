//! Integration tests for design packs, runtime pack switching, and recipe size presets.
use anyhow::Result;
use solor::{Draw, NodeId, SharedString, Styled, Ui, ViewId, component, div, layout::Size, px};
use solor_widgets::{
    Button, ButtonGroup, ButtonGroupItem, ButtonSpec, ButtonState, ButtonStyle, ControlSize,
    DesignPack, SplitButton, StylePatch, TextInput, ThemeMode, ThemePalette, ThemeRuntime, Token,
    UnstyledTheme, WidgetStyled, WidgetTheme, WidgetThemeRuntime, provide_theme,
    provide_widget_theme,
};

fn accept(ui: &mut Ui, view: ViewId) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(400.0),
            height: px(200.0),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

fn button_height(ui: &Ui, view: ViewId, node: NodeId) -> f32 {
    ui.geometry(view, node)
        .expect("mounted button")
        .metrics
        .size
        .height
        .get()
}

fn buttons(ui: &Ui, view: ViewId) -> Result<Vec<NodeId>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if tree
            .get(node)
            .is_some_and(|sem| sem.role == solor::semantics::Role::Button)
        {
            out.push(node);
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

/// A legacy pack whose button geometry differs from the neutral pack in base and size presets.
fn compact_pack() -> DesignPack {
    let mut pack = DesignPack::neutral();
    pack.name = "compact".into();
    let button = pack.styles.recipe_mut("button").expect("button recipe");
    button.base = std::mem::take(&mut button.base).h(px(24.0));
    button
        .sizes
        .insert(ControlSize::Lg, StylePatch::default().h(px(30.0)));
    button.sizes.remove(&ControlSize::Sm);
    pack
}

/// A [`WidgetTheme`] whose button geometry differs from [`UnstyledTheme`] in base and size presets.
struct CompactButtonTheme {
    mode: ThemeMode,
}

impl WidgetTheme for CompactButtonTheme {
    fn name(&self) -> &'static str {
        "compact"
    }

    fn mode(&self) -> ThemeMode {
        self.mode
    }

    fn palette(&self) -> ThemePalette {
        ThemePalette::default()
    }

    fn button_style(&self, spec: ButtonSpec<'_>, state: ButtonState) -> ButtonStyle {
        let mut style = ButtonStyle::unstyled(spec, state);
        style.height = match spec.size {
            ControlSize::Lg => px(30.0).into(),
            ControlSize::Sm | ControlSize::Md => px(24.0).into(),
        };
        style
    }
}

fn mount(ui: &mut Ui, runtime: WidgetThemeRuntime) -> Result<ViewId> {
    let view = ui.mount(component(move |_| {
        provide_widget_theme(
            runtime,
            div()
                .child(Button::new("Base"))
                .child(Button::new("Small").size(ControlSize::Sm))
                .child(Button::new("Large").size(ControlSize::Lg)),
        )
    }))?;
    accept(ui, view)?;
    Ok(view)
}

fn heights(ui: &Ui, view: ViewId) -> Result<Vec<f32>> {
    Ok(buttons(ui, view)?
        .into_iter()
        .map(|node| button_height(ui, view, node))
        .collect())
}

#[test]
fn unstyled_theme_supplies_the_size_presets() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let view = mount(&mut ui, runtime)?;
    assert_eq!(heights(&ui, view)?, [34.0, 28.0, 42.0]);
    Ok(())
}

#[test]
fn applying_a_widget_theme_replaces_geometry_and_bumps_revision() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), UnstyledTheme);
    let view = mount(&mut ui, runtime)?;
    let revision = runtime.revision(&ui.context())?;

    runtime.set(
        &mut ui.context(),
        CompactButtonTheme {
            mode: ThemeMode::Dark,
        },
    )?;
    accept(&mut ui, view)?;
    assert_eq!(heights(&ui, view)?, [24.0, 24.0, 30.0]);
    assert_eq!(runtime.mode(&ui.context())?, ThemeMode::Dark);
    assert_eq!(runtime.revision(&ui.context())?, revision + 1);

    runtime.set(&mut ui.context(), UnstyledTheme)?;
    accept(&mut ui, view)?;
    assert_eq!(heights(&ui, view)?, [34.0, 28.0, 42.0]);
    Ok(())
}

#[test]
fn invalid_packs_are_rejected_without_changing_the_runtime() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::default_in(&mut ui.context());
    let revision = runtime.revision(&ui.context())?;

    let mut unknown_token = DesignPack::neutral();
    unknown_token.styles.recipe_mut("button")?.sizes.insert(
        ControlSize::Sm,
        StylePatch::default().h(Token::new("missing")),
    );
    let error = runtime
        .apply_design(&mut ui.context(), unknown_token)
        .expect_err("size presets are validated");
    assert!(error.path.contains("sizes.Sm"), "{error}");

    // The remaining color overrides name only "dark", so the theme stays valid.
    let mut missing_mode = DesignPack::neutral();
    missing_mode.theme.modes.remove("light");
    runtime
        .apply_design(&mut ui.context(), missing_mode)
        .expect_err("the active mode must exist in the pack");

    assert_eq!(runtime.revision(&ui.context())?, revision);
    assert_eq!(runtime.mode(&ui.context())?, "light");
    Ok(())
}

#[test]
fn neutral_button_group_and_split_button_match_button_height_and_flush_joins() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::default_in(&mut ui.context());
    let selected = ui.context().signal(SharedString::from("week"));
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .p(px(12.0))
                .gap(px(10.0))
                .child(Button::new("Primary").variant("primary"))
                .child(ButtonGroup::new(
                    selected,
                    [
                        ButtonGroupItem::new(SharedString::from("day"), "Day"),
                        ButtonGroupItem::new(SharedString::from("week"), "Week"),
                        ButtonGroupItem::new(SharedString::from("month"), "Month"),
                    ],
                ))
                .child(SplitButton::new("Publish")),
        )
    }))?;
    accept(&mut ui, view)?;

    let nodes = buttons(&ui, view)?;
    assert_eq!(nodes.len(), 6);
    for &node in &nodes {
        assert_eq!(button_height(&ui, view, node), 34.0);
    }

    let rect = |ui: &Ui, node: NodeId| {
        let g = ui.geometry(view, node).expect("button geometry");
        let left = g.origin.x.get();
        let right = left + g.metrics.size.width.get();
        (left, right)
    };
    let (day_l, day_r) = rect(&ui, nodes[1]);
    let (week_l, week_r) = rect(&ui, nodes[2]);
    let (month_l, month_r) = rect(&ui, nodes[3]);
    assert!(
        (week_l - (day_r - 1.0)).abs() < 0.01,
        "middle segment should collapse 1px border onto first segment ({week_l} vs {day_r})"
    );
    assert!(
        (month_l - (week_r - 1.0)).abs() < 0.01,
        "last segment should collapse 1px border onto middle segment ({month_l} vs {week_r})"
    );
    let initial_span = month_r - day_l;

    // Switching selection must not shift the joined group width by 1px.
    ui.context().set(selected, SharedString::from("day"))?;
    accept(&mut ui, view)?;
    let (day_l2, _) = rect(&ui, nodes[1]);
    let (_, month_r2) = rect(&ui, nodes[3]);
    assert!((month_r2 - day_l2 - initial_span).abs() < 0.01);

    let (_, lead_r) = rect(&ui, nodes[4]);
    let (trail_l, _) = rect(&ui, nodes[5]);
    assert!(
        (trail_l - (lead_r - 1.0)).abs() < 0.01,
        "split button halves should join flush without a gap ({trail_l} vs {lead_r})"
    );
    Ok(())
}

#[test]
fn neutral_input_renders_outside_static_label_and_keeps_resting_placeholder() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::default_in(&mut ui.context());
    let state = ui.context().signal(solor::text::TextInputState::new(""));
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div().p(px(16.0)).child(
                TextInput::new(state)
                    .label("Workspace")
                    .placeholder("solor-app"),
            ),
        )
    }))?;
    accept(&mut ui, view)?;
    let frame = ui.record_frame(view)?;

    let mut label_y = None;
    let mut placeholder_y = None;
    for draw in frame.draws() {
        if let Draw::Text {
            origin, paragraph, ..
        } = draw
        {
            match paragraph.text.as_ref() {
                "Workspace" => label_y = Some(origin.y.get()),
                "solor-app" => placeholder_y = Some(origin.y.get()),
                "" => {}
                other => panic!("unexpected text draw: {other}"),
            }
        }
    }
    let label_y = label_y.expect("outside static label must render");
    let placeholder_y = placeholder_y.expect("resting placeholder must remain visible");
    assert!(
        placeholder_y - label_y > 18.0,
        "outside label should sit above the 34px input box (label_y={label_y}, placeholder_y={placeholder_y})"
    );
    Ok(())
}

#[test]
fn default_runtimes_share_neutral_tables_while_staying_isolated_on_mutation() -> Result<()> {
    use std::rc::Rc;

    use solor_widgets::{ThemeStore, default_theme};

    let mut ui = Ui::new();
    let rt_a = ThemeRuntime::default_in(&mut ui.context());
    let rt_b = ThemeRuntime::default_in(&mut ui.context());
    let custom_store = ThemeStore::new(default_theme(), "light")?;
    let rt_c = ThemeRuntime::new(&mut ui.context(), custom_store, "neutral")?;

    {
        let cx = ui.context();
        let state_a = cx.read(rt_a.state_signal())?;
        let state_b = cx.read(rt_b.state_signal())?;
        let state_c = cx.read(rt_c.state_signal())?;
        assert!(Rc::ptr_eq(&state_a.store, &state_b.store));
        assert!(Rc::ptr_eq(&state_a.styles, &state_b.styles));
        assert!(Rc::ptr_eq(&state_a.styles, &state_c.styles));
    }

    // Mutating rt_a mode or design pack must not affect rt_b or future defaults.
    rt_a.set_mode(&mut ui.context(), "dark")?;
    assert_eq!(rt_a.mode(&ui.context())?, "dark");
    assert_eq!(rt_b.mode(&ui.context())?, "light");

    rt_a.apply_design(&mut ui.context(), compact_pack())?;
    let rt_d = ThemeRuntime::default_in(&mut ui.context());
    {
        let cx = ui.context();
        let state_a = cx.read(rt_a.state_signal())?;
        let state_b = cx.read(rt_b.state_signal())?;
        let state_d = cx.read(rt_d.state_signal())?;
        assert!(!Rc::ptr_eq(&state_a.styles, &state_b.styles));
        assert!(Rc::ptr_eq(&state_b.styles, &state_d.styles));
        assert!(Rc::ptr_eq(&state_b.store, &state_d.store));
    }
    Ok(())
}
