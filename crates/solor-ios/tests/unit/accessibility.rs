use super::*;
use solor::{
    SharedString, ViewFrame,
    layout::Size,
    platform::{Presentation, UiWindow, ViewRenderer, WindowHandler},
    px,
    raster::RasterScale,
};
use std::collections::HashMap;

struct NoopPresentation;
impl Presentation for NoopPresentation {
    type Frame<'a> = ();
}

struct NoopRenderer;
impl ViewRenderer for NoopRenderer {
    type Target = NoopPresentation;
    fn render(
        &mut self,
        _frame: ViewFrame,
        _size: Size,
        _scale: RasterScale,
        _reset: bool,
    ) -> anyhow::Result<()> {
        Ok(())
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> SurfaceRect {
    SurfaceRect::new(px(x), px(y), px(w), px(h))
}

fn dummy_node_id(raw: u64) -> SemanticNodeId {
    let mut window = UiWindow::with_renderer(
        solor::Ui::new(),
        solor::component(|_| solor::div()),
        NoopRenderer,
    )
    .expect("mount dummy view");
    window
        .set_semantics_enabled(true)
        .expect("enable semantics");
    let tree = window
        .semantic_tree()
        .expect("snapshot")
        .expect("semantic tree");
    SemanticNodeId::synthetic(tree.root.owner(), raw)
}

fn make_node(id: SemanticNodeId, role: Role) -> SemanticNode {
    SemanticNode {
        id,
        automation_id: None,
        role,
        children: Vec::new(),
        bounds: Some(rect(0.0, 0.0, 100.0, 44.0)),
        label: None,
        description: None,
        placeholder: None,
        value: None,
        numeric_value: None,
        min_value: None,
        max_value: None,
        step_value: None,
        checked: None,
        selected: None,
        expanded: None,
        orientation: None,
        level: None,
        position_in_set: None,
        size_of_set: None,
        row_index: None,
        column_index: None,
        row_count: None,
        column_count: None,
        live: LiveRegion::Off,
        modal: false,
        redacted: false,
        text_selection: None,
        text_selection_bounds: None,
        text_run: None,
        labelled_by: None,
        described_by: None,
        controls: None,
        disabled: false,
        read_only: false,
        focusable: false,
        actions: Vec::new(),
    }
}

#[test]
fn projects_buttons_switches_sliders_and_redacted_passwords() {
    let root_id = dummy_node_id(1);
    let heading_id = dummy_node_id(2);
    let btn_id = dummy_node_id(3);
    let btn_label_id = dummy_node_id(4);
    let switch_id = dummy_node_id(5);
    let slider_id = dummy_node_id(6);
    let pwd_id = dummy_node_id(7);

    let mut root = make_node(root_id, Role::Window);
    root.children = vec![heading_id, btn_id, switch_id, slider_id, pwd_id];

    let mut heading = make_node(heading_id, Role::Heading);
    heading.label = Some(SharedString::from("Settings"));

    let mut btn = make_node(btn_id, Role::Button);
    btn.children = vec![btn_label_id];
    btn.actions = vec![SemanticActionKind::Click];

    let mut btn_label = make_node(btn_label_id, Role::Label);
    btn_label.label = Some(SharedString::from("Save"));

    let mut sw = make_node(switch_id, Role::Switch);
    sw.label = Some(SharedString::from("Wi-Fi"));
    sw.checked = Some(Checked::Checked);
    sw.actions = vec![SemanticActionKind::Click];

    let mut slider = make_node(slider_id, Role::Slider);
    slider.label = Some(SharedString::from("Volume"));
    slider.numeric_value = Some(0.5);
    slider.min_value = Some(0.0);
    slider.max_value = Some(1.0);
    slider.actions = vec![SemanticActionKind::Increment, SemanticActionKind::Decrement];

    let mut pwd = make_node(pwd_id, Role::PasswordInput);
    pwd.label = Some(SharedString::from("Passcode"));
    pwd.redacted = true;
    pwd.focusable = true;

    let mut nodes = HashMap::new();
    for node in [root, heading, btn, btn_label, sw, slider, pwd] {
        nodes.insert(node.id, node);
    }

    let mut proj = VoiceOverProjection::default();
    let diff = proj.apply_tree(SemanticTree {
        generation: 1,
        root: root_id,
        nodes,
        focused: Some(btn_id),
    });

    assert!(diff.structure_changed);
    assert_eq!(diff.focus_changed, Some(btn_id));
    // Window container is omitted because children are exposed; Button's child Label is folded in.
    assert_eq!(proj.elements().len(), 5);

    let vo_heading = &proj.elements()[0];
    assert_eq!(vo_heading.label.as_deref(), Some("Settings"));
    assert!(vo_heading.traits.header);

    let vo_btn = &proj.elements()[1];
    assert_eq!(vo_btn.label.as_deref(), Some("Save"));
    assert!(vo_btn.traits.button);
    assert_eq!(proj.activation_action(btn_id), Some(SemanticAction::Click));

    let vo_sw = &proj.elements()[2];
    assert_eq!(vo_sw.label.as_deref(), Some("Wi-Fi"));
    assert_eq!(vo_sw.value.as_deref(), Some("1"));
    assert!(vo_sw.traits.toggle_button && vo_sw.traits.selected);

    let vo_slider = &proj.elements()[3];
    assert_eq!(vo_slider.label.as_deref(), Some("Volume"));
    assert_eq!(vo_slider.value.as_deref(), Some("50%"));
    assert!(vo_slider.traits.adjustable && vo_slider.can_increment && vo_slider.can_decrement);

    let vo_pwd = &proj.elements()[4];
    assert_eq!(vo_pwd.label.as_deref(), Some("Passcode"));
    assert_eq!(vo_pwd.value.as_deref(), Some("Secure text"));
}

#[test]
fn applies_incremental_updates_and_emits_live_region_announcements() {
    let root_id = dummy_node_id(10);
    let status_id = dummy_node_id(11);

    let mut root = make_node(root_id, Role::Window);
    root.children = vec![status_id];

    let mut status = make_node(status_id, Role::Status);
    status.label = Some(SharedString::from("Idle"));
    status.live = LiveRegion::Polite;

    let mut nodes = HashMap::new();
    nodes.insert(root_id, root);
    nodes.insert(status_id, status.clone());

    let mut proj = VoiceOverProjection::default();
    let initial = proj.apply_tree(SemanticTree {
        generation: 1,
        root: root_id,
        nodes,
        focused: None,
    });
    assert!(initial.announcements.is_empty());

    status.label = Some(SharedString::from("Saved 3 items"));
    let update = proj.apply_update(SemanticUpdate {
        generation: 2,
        root: root_id,
        updated: vec![status],
        removed: Vec::new(),
        focused: None,
    });
    assert!(!update.structure_changed);
    assert!(update.properties_changed);
    assert_eq!(update.announcements, vec!["Saved 3 items".to_owned()]);
    assert_eq!(proj.elements()[0].label.as_deref(), Some("Saved 3 items"));
}
