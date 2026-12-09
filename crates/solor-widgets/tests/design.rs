//! Integration tests for design packs, runtime pack switching, and recipe size presets.
use anyhow::Result;
use solor::{NodeId, Ui, ViewId, component, div, layout::Size, px};
use solor_widgets::{
    Button, ControlSize, DesignPack, MaterialMode, StylePatch, ThemeRuntime, Token, WidgetStyled,
    provide_theme,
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

/// A pack whose button geometry differs from the neutral pack in base and size presets.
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

fn mount(ui: &mut Ui, runtime: ThemeRuntime) -> Result<ViewId> {
    let view = ui.mount(component(move |_| {
        provide_theme(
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
fn neutral_pack_supplies_the_size_presets() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::default_in(&mut ui.context());
    let view = mount(&mut ui, runtime)?;
    assert_eq!(heights(&ui, view)?, [34.0, 28.0, 44.0]);
    Ok(())
}

#[test]
fn applying_a_pack_replaces_geometry_and_keeps_mode_and_material() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::default_in(&mut ui.context());
    runtime.set_mode(&mut ui.context(), "dark")?;
    let view = mount(&mut ui, runtime)?;
    let revision = runtime.revision(&ui.context())?;

    runtime.apply_design(&mut ui.context(), compact_pack())?;
    accept(&mut ui, view)?;
    // Sm is absent from the compact pack, so that button keeps the pack's base geometry.
    assert_eq!(heights(&ui, view)?, [24.0, 24.0, 30.0]);
    assert_eq!(runtime.mode(&ui.context())?, "dark");
    assert_eq!(runtime.material_mode(&ui.context())?, MaterialMode::Plain);
    assert_eq!(runtime.revision(&ui.context())?, revision + 1);

    runtime.apply_design(&mut ui.context(), DesignPack::neutral())?;
    accept(&mut ui, view)?;
    assert_eq!(heights(&ui, view)?, [34.0, 28.0, 44.0]);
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
