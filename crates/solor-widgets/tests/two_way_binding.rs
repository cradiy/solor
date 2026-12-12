//! Integration test verifying two-way `Signal<T>` bindings across interactive controls
//! without manual `on_change` writeback callbacks.
use anyhow::Result;
use solor::{
    NodeId, SharedString, Styled, Ui, ViewId, component, div,
    layout::Size,
    px,
    semantics::{Role, SemanticAction},
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Checkbox, NumberInput, RadioGroup, RadioOption, Segment, Segmented, Slider, SplitButton,
    Switch, Tab, Tabs, WidgetThemeRuntime, provide_widget_theme,
};

fn accept(ui: &mut Ui, view: ViewId) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(600.0),
            height: px(480.0),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

fn find_nodes(ui: &Ui, view: ViewId, role: Role) -> Result<Vec<(NodeId, String)>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == role
        {
            out.push((node, sem.label.as_deref().unwrap_or("").to_owned()));
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

#[test]
fn interactive_controls_update_two_way_signals_without_on_change_writeback() -> Result<()> {
    let mut ui = Ui::new();
    let checked = ui.context().signal(false);
    let switched = ui.context().signal(false);
    let volume = ui.context().signal(20.0_f64);
    let radio = ui.context().signal(Some(SharedString::from("a")));
    let seg = ui.context().signal(SharedString::from("day"));
    let tab = ui.context().signal(SharedString::from("one"));
    let num = ui.context().signal(10.0_f64);
    let split_open = ui.context().signal(false);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        provide_widget_theme(
            runtime,
            div()
                .flex_col()
                .p(px(16.0))
                .gap(px(12.0))
                .child(Checkbox::new(checked).label("Notify"))
                .child(Switch::new(switched).label("Wifi"))
                .child(Slider::new(volume).accessible_label("Volume"))
                .child(RadioGroup::new(
                    [
                        RadioOption::new("a", "Alpha"),
                        RadioOption::new("b", "Beta"),
                    ],
                    radio,
                ))
                .child(Segmented::new(
                    [Segment::new("day", "Day"), Segment::new("week", "Week")],
                    seg,
                ))
                .child(Tabs::new(
                    [Tab::new("one", "One"), Tab::new("two", "Two")],
                    tab,
                ))
                .child(
                    NumberInput::new()
                        .value(num)
                        .step(5.0)
                        .accessible_label("Count"),
                )
                .child(SplitButton::new("Send").open(split_open)),
        )
    }))?;
    accept(&mut ui, view)?;

    // 1) Checkbox toggles `checked` signal directly.
    let cb_node = find_nodes(&ui, view, Role::CheckBox)?[0].0;
    assert!(ui.dispatch_semantic_action(view, cb_node, SemanticAction::Click)?);
    accept(&mut ui, view)?;
    assert!(*ui.context().read(checked)?);

    // 2) Switch toggles `switched` signal directly.
    let sw_node = find_nodes(&ui, view, Role::Switch)?[0].0;
    assert!(ui.dispatch_semantic_action(view, sw_node, SemanticAction::Click)?);
    accept(&mut ui, view)?;
    assert!(*ui.context().read(switched)?);

    // 3) Slider increments `volume` signal directly.
    let sl_node = find_nodes(&ui, view, Role::Slider)?[0].0;
    assert!(ui.dispatch_semantic_action(view, sl_node, SemanticAction::Increment)?);
    accept(&mut ui, view)?;
    assert_eq!(*ui.context().read(volume)?, 21.0);

    // 4) RadioGroup updates `radio` signal directly.
    let beta_node = find_nodes(&ui, view, Role::Radio)?
        .into_iter()
        .find(|(_, l)| l == "Beta")
        .expect("Beta radio")
        .0;
    assert!(ui.dispatch_semantic_action(view, beta_node, SemanticAction::Click)?);
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(radio)?.as_deref(), Some("b"));

    // 5) Segmented updates `seg` signal directly.
    let week_node = find_nodes(&ui, view, Role::Radio)?
        .into_iter()
        .find(|(_, l)| l == "Week")
        .expect("Week segment")
        .0;
    assert!(ui.dispatch_semantic_action(view, week_node, SemanticAction::Click)?);
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(seg)?.as_ref(), "week");

    // 6) Tabs updates `tab` signal directly.
    let tab_two = find_nodes(&ui, view, Role::Tab)?
        .into_iter()
        .find(|(_, l)| l == "Two")
        .expect("Tab Two")
        .0;
    assert!(ui.dispatch_semantic_action(view, tab_two, SemanticAction::Click)?);
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(tab)?.as_ref(), "two");

    // 7) NumberInput increments `num` signal directly.
    let spin = find_nodes(&ui, view, Role::SpinButton)?[0].0;
    assert!(ui.dispatch_semantic_action(view, spin, SemanticAction::Increment)?);
    accept(&mut ui, view)?;
    assert_eq!(*ui.context().read(num)?, 15.0);

    // 8) SplitButton menu trigger toggles `split_open` signal directly.
    let menu_btn = find_nodes(&ui, view, Role::Button)?
        .into_iter()
        .find(|(_, l)| l == "More options")
        .expect("SplitButton menu trigger")
        .0;
    assert!(ui.dispatch_semantic_action(view, menu_btn, SemanticAction::Click)?);
    accept(&mut ui, view)?;
    assert!(*ui.context().read(split_open)?);

    Ok(())
}
