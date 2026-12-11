//! Integration tests for [`SearchBar`]: shared single-line editing behavior and recipe-driven
//! container geometry across design packs.
use anyhow::Result;
use solor::{
    NodeId, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::Size,
    px,
    semantics::{Role, SemanticAction},
    text::{Preedit, TextInputEvent, TextInputState},
};
use solor_widgets::{DesignPack, SearchBar, ThemeRuntime, WidgetStyled, provide_theme};

const FONT: &[u8] = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");

fn accept(ui: &mut Ui, view: ViewId) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(420.0),
            height: px(120.0),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

fn key(key: Key) -> KeyEvent {
    KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn find_node(ui: &Ui, view: ViewId, role: Role, label: Option<&str>) -> Result<NodeId> {
    let tree = ui.semantic_tree(view)?;
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == role
            && label.is_none_or(|l| sem.label.as_deref() == Some(l))
        {
            return Ok(node);
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    anyhow::bail!("missing {role:?} node {label:?}")
}

/// Mounted search bar fixture: UI, view, query state, and the `on_change` log.
type Mounted = (
    Ui,
    ViewId,
    solor::Signal<TextInputState>,
    solor::Signal<Vec<String>>,
);

fn mount(pack: DesignPack) -> Result<Mounted> {
    let mut ui = Ui::with_font(FONT.to_vec())?;
    let runtime = ThemeRuntime::from_design(&mut ui.context(), pack, "light")?;
    let state = ui.context().signal(TextInputState::new(""));
    let changes = ui.context().signal(Vec::<String>::new());
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div().p(px(12.0)).w(px(396.0)).child(
                SearchBar::new(state)
                    .placeholder("Search")
                    .on_change(move |value, cx| {
                        cx.update_in_place(changes, |log| log.push(value.to_owned()))
                    }),
            ),
        )
    }))?;
    accept(&mut ui, view)?;
    Ok((ui, view, state, changes))
}

#[test]
fn search_bar_shares_text_input_editing_ime_undo_and_clear() -> Result<()> {
    let (mut ui, view, state, changes) = mount(DesignPack::neutral())?;
    let field = find_node(&ui, view, Role::TextInput, None)?;
    ui.focus(view, field)?;
    accept(&mut ui, view)?;

    for ch in ['a', 'b', 'c'] {
        ui.dispatch_key(view, &key(Key::Character(ch)))?;
    }
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(state)?.text(), "abc");
    assert_eq!(*ui.context().read(changes)?, ["a", "ab", "abc"]);

    // Caret-aware editing: move left once, then delete the character before the caret.
    ui.dispatch_key(view, &key(Key::Named(NamedKey::ArrowLeft)))?;
    ui.dispatch_key(view, &key(Key::Backspace))?;
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(state)?.text(), "ac");

    // Keys pressed during IME composition must not insert text; only the commit does.
    assert!(ui.dispatch_text_input(
        view,
        TextInputEvent::Preedit(Preedit {
            text: "zh".into(),
            selection: None,
        }),
    )?);
    ui.dispatch_key(view, &key(Key::Character('x')))?;
    assert!(ui.dispatch_text_input(view, TextInputEvent::Commit("中".into()))?);
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(state)?.text(), "a中c");
    assert!(ui.context().read(state)?.preedit().is_none());

    // Undo restores the text before the last edit.
    let undo = KeyEvent {
        modifiers: Modifiers::secondary_key(),
        ..key(Key::Character('z'))
    };
    ui.dispatch_key(view, &undo)?;
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(state)?.text(), "ac");

    // The shared clear button empties the query and reports the change once.
    let clear = find_node(&ui, view, Role::Button, Some("Clear input"))?;
    let before = ui.context().read(changes)?.len();
    assert!(ui.dispatch_semantic_action(view, clear, SemanticAction::Click)?);
    accept(&mut ui, view)?;
    assert_eq!(ui.context().read(state)?.text(), "");
    let log = ui.context().read(changes)?.clone();
    assert_eq!(log.len(), before + 1);
    assert_eq!(log.last().map(String::as_str), Some(""));
    Ok(())
}

#[test]
fn search_bar_recipe_drives_shape_in_both_packs() -> Result<()> {
    let mut tall_pill = DesignPack::neutral();
    tall_pill.name = "tall_pill".into();
    let recipe = tall_pill.styles.recipe_mut("search_bar")?;
    recipe.base = std::mem::take(&mut recipe.base)
        .h(px(56.0))
        .rounded(px(9999.0))
        .border(px(0.0));

    for (pack, expected_height) in [(tall_pill, 56.0), (DesignPack::neutral(), 40.0)] {
        pack.validate()?;
        let (ui, view, _, _) = mount(pack)?;
        let field = find_node(&ui, view, Role::TextInput, None)?;
        let bounds = ui
            .semantic_tree(view)?
            .get(field)
            .and_then(|n| n.bounds)
            .expect("search field bounds");
        // The editable region fills the bar height minus at most a 1px border on each side.
        let height = bounds.size.height.get();
        assert!(
            (expected_height - 2.0..=expected_height).contains(&height),
            "unexpected search field height {height} (expected ~{expected_height})"
        );
        assert!(
            bounds.size.width.get() > 300.0,
            "search bar must fill its container"
        );
    }
    Ok(())
}
