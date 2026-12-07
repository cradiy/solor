//! Integration tests for [`Badge`], [`Badged`], and [`BadgeHandle`].
use std::cell::Cell;
use std::rc::Rc;

use anyhow::Result;
use solor::{
    Draw, NodeId, Styled, Ui, ViewId, component, div,
    keyboard::Modifiers,
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Move, Up},
        PointerKind, PointerSample,
    },
    px,
    semantics::Role,
};
use solor_widgets::{
    Badge, BadgeContent, BadgeCorner, BadgeHandle, BadgePart, Badged, Button, ResolveContext,
    ThemeRuntime, ThemeStore, Token, WidgetStyled, default_styles, default_theme,
    format_badge_content, provide_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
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

fn paint_subtree(ui: &mut Ui, view: ViewId, node: NodeId, commands: &mut Vec<Draw>) -> Result<()> {
    ui.paint(view, node, commands)?;
    let children: Vec<NodeId> = ui.children(view, node)?.collect();
    for child in children {
        paint_subtree(ui, view, child, commands)?;
    }
    Ok(())
}

fn view_rect(ui: &Ui, view: ViewId, target: NodeId) -> Result<SurfaceRect> {
    let mut stack = vec![(ui.root(view)?, px(0.0), px(0.0))];
    while let Some((node, ox, oy)) = stack.pop() {
        let geom = ui.geometry(view, node).expect("laid-out node geometry");
        let abs_x = ox + geom.origin.x;
        let abs_y = oy + geom.origin.y;
        if node == target {
            return Ok(SurfaceRect {
                origin: Origin { x: abs_x, y: abs_y },
                size: geom.metrics.size,
            });
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        for child in children.into_iter().rev() {
            stack.push((child, abs_x, abs_y));
        }
    }
    anyhow::bail!("node not found in view")
}

#[test]
fn badge_recipe_and_variants_resolve_in_light_and_dark_modes() -> Result<()> {
    let theme = default_theme();
    let styles = default_styles();
    let badge_recipe = styles.recipe("badge")?;
    assert!(badge_recipe.parts.contains("label"));
    assert!(styles.recipe("tag").is_err(), "tag recipe must be removed");

    for mode in ["light", "dark"] {
        let context = ResolveContext::new(&theme, mode, "neutral")?;

        Badge::text("OK").validate(&context, &styles)?;
        for variant in ["success", "warning", "error", "info", "accent", "neutral"] {
            Badge::text("V")
                .variant(variant)
                .part(BadgePart::Label, |s| s.font_weight(700))
                .validate(&context, &styles)?;
        }

        assert!(
            Badge::text("BadVariant")
                .variant("missing_variant")
                .validate(&context, &styles)
                .is_err()
        );
        assert!(
            Badge::text("BadToken")
                .part(BadgePart::Label, |s| s
                    .text_color(Token::new("unknown_color")))
                .validate(&context, &styles)
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn badge_count_limit_show_zero_and_single_line_text_bounds() -> Result<()> {
    assert_eq!(
        format_badge_content(&BadgeContent::Count(0), Some(99), false),
        None
    );
    assert_eq!(
        format_badge_content(&BadgeContent::Count(0), Some(99), true).as_deref(),
        Some("0")
    );
    assert_eq!(
        format_badge_content(&BadgeContent::Count(128), Some(99), false).as_deref(),
        Some("99+")
    );
    assert_eq!(
        format_badge_content(&BadgeContent::Count(128), None, false).as_deref(),
        Some("128")
    );
    assert_eq!(
        format_badge_content(&BadgeContent::Dot, Some(99), true),
        None
    );
    assert_eq!(
        format_badge_content(&BadgeContent::Text("".into()), Some(99), true),
        None
    );

    let mut ui = Ui::new();
    let view = ui.mount(component(|cx| {
        let store = ThemeStore::new(default_theme(), "light").unwrap();
        let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();
        provide_theme(
            runtime,
            div()
                .flex()
                .flex_row()
                .gap(px(12.0))
                .child(Badge::text("BETA").variant("accent"))
                .child(Badge::count(128u64).variant("error"))
                .child(Badge::count(0u64)),
        )
    }))?;

    accept(&mut ui, view, 400.0, 200.0)?;
    let status_nodes = find_nodes_by_role(&ui, view, Role::Status)?;
    assert_eq!(status_nodes.len(), 2, "zero count badge should stay hidden");

    // Verify "BETA" and "99+" stay compact single-line 20px pills (never vertically wrapped).
    for node in status_nodes {
        let rect = view_rect(&ui, view, node)?;
        assert!(
            rect.size.height.get() <= 21.0,
            "badge pill wrapped vertically: rect={rect:?}"
        );
        assert!(
            rect.size.width.get() >= 28.0,
            "badge pill appears truncated/wrapped: rect={rect:?}"
        );
    }
    Ok(())
}

#[test]
fn badged_corner_overlay_and_drag_to_dismiss_lifecycle() -> Result<()> {
    let dismissed_calls = Rc::new(Cell::new(0usize));
    let button_clicks = Rc::new(Cell::new(0usize));
    let handle_slot: Rc<Cell<Option<BadgeHandle>>> = Rc::new(Cell::new(None));

    let mut ui = Ui::new();
    let view = {
        let dismissed_calls = Rc::clone(&dismissed_calls);
        let button_clicks = Rc::clone(&button_clicks);
        let handle_slot = Rc::clone(&handle_slot);
        ui.mount(component(move |cx| {
            let store = ThemeStore::new(default_theme(), "light").unwrap();
            let runtime = ThemeRuntime::new(cx, store, "neutral").unwrap();
            let handle = BadgeHandle::new(cx);
            handle_slot.set(Some(handle.clone()));

            let wrapped = Badged::new(
                Button::new("Inbox").on_press(move |_| {
                    button_clicks.set(button_clicks.get() + 1);
                    Ok(())
                }),
                Badge::count(12u64)
                    .variant("error")
                    .dismissible(true)
                    .animated(false)
                    .dismiss_threshold(px(72.0))
                    .handle(handle)
                    .on_dismiss(move |_| {
                        dismissed_calls.set(dismissed_calls.get() + 1);
                        Ok(())
                    }),
            )
            .corner(BadgeCorner::TopRight);

            provide_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .p(px(48.0))
                    .flex()
                    .items_start()
                    .child(wrapped),
            )
        }))?
    };

    accept(&mut ui, view, 420.0, 260.0)?;
    let badge_node = find_nodes_by_role(&ui, view, Role::Status)?[0];
    let rect = view_rect(&ui, view, badge_node)?;
    let start_x = rect.origin.x.get() + rect.size.width.get() * 0.5;
    let start_y = rect.origin.y.get() + rect.size.height.get() * 0.5;

    // Drag short of threshold (30px < 72px): paints elastic tether, then snaps back without dismissing.
    ui.dispatch_pointer(view, Down(mouse_sample(1, start_x, start_y), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(1, start_x + 30.0, start_y)))?;
    accept(&mut ui, view, 420.0, 260.0)?;
    let root = ui.root(view)?;
    let mut draws = Vec::new();
    paint_subtree(&mut ui, view, root, &mut draws)?;
    assert!(
        draws.iter().any(|cmd| matches!(cmd, Draw::Polygon { .. })),
        "dragging dismissible badge inside threshold should paint elastic tether polygon"
    );
    ui.dispatch_pointer(view, Up(mouse_sample(1, start_x + 30.0, start_y), Primary))?;
    accept(&mut ui, view, 420.0, 260.0)?;
    assert_eq!(dismissed_calls.get(), 0);
    assert_eq!(find_nodes_by_role(&ui, view, Role::Status)?.len(), 1);

    // Drag past threshold (96px >= 72px): dismisses and invokes on_dismiss once.
    ui.dispatch_pointer(view, Down(mouse_sample(2, start_x, start_y), Primary))?;
    ui.dispatch_pointer(view, Move(mouse_sample(2, start_x + 96.0, start_y)))?;
    ui.dispatch_pointer(view, Up(mouse_sample(2, start_x + 96.0, start_y), Primary))?;
    accept(&mut ui, view, 420.0, 260.0)?;
    assert_eq!(dismissed_calls.get(), 1);
    assert_eq!(
        find_nodes_by_role(&ui, view, Role::Status)?.len(),
        0,
        "dismissed badge should disappear"
    );

    // Programmatic reset restores the badge without re-firing on_dismiss.
    let handle = handle_slot.take().expect("badge handle");
    {
        let mut cx = ui.context();
        handle.reset(&mut cx)?;
    }
    accept(&mut ui, view, 420.0, 260.0)?;
    assert_eq!(dismissed_calls.get(), 1);
    assert_eq!(
        find_nodes_by_role(&ui, view, Role::Status)?.len(),
        1,
        "reset badge should reappear"
    );
    assert_eq!(
        button_clicks.get(),
        0,
        "dragging dismissible badge must not trigger wrapped button press"
    );

    Ok(())
}
