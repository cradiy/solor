//! Tests for `Div::keyed_children` and `PaintContext::view_bounds`.
use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    Styled, Ui, component, div,
    layout::{Origin, Size},
    platform::SurfaceRect,
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    semantics::Role,
};

fn mouse(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: Default::default(),
    }
}

fn accept(ui: &mut Ui, view: solor::ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let (_, pointer) = ui.record_frame(view)?.into_parts();
    ui.accept_pointer_frame(pointer)?;
    Ok(())
}

fn labels_by_x(ui: &mut Ui, view: solor::ViewId) -> Result<Vec<(String, f32)>> {
    let tree = ui.semantic_tree(view)?;
    let mut items: Vec<_> = tree
        .nodes
        .values()
        .filter(|n| n.role == Role::Button)
        .map(|n| {
            (
                n.label.as_deref().unwrap_or("").to_owned(),
                n.bounds.map_or(0.0, |b| b.origin.x.get()),
            )
        })
        .collect();
    items.sort_by(|a, b| a.1.total_cmp(&b.1));
    Ok(items)
}

#[test]
fn keyed_children_preserve_item_state_across_reorders_and_keep_fixed_siblings() -> Result<()> {
    let mut ui = Ui::new();
    let keys = ui.context().signal(vec![1_u64, 2_u64, 3_u64]);
    let mounts: Rc<RefCell<Vec<u64>>> = Rc::new(RefCell::new(Vec::new()));
    let mounts_clone = mounts.clone();

    let view = ui.mount(component(move |_| {
        let mounts_inner = mounts_clone.clone();
        div()
            .flex()
            .flex_row()
            .child(
                div()
                    .w(px(30.0))
                    .h(px(30.0))
                    .role(Role::Button)
                    .label("lead"),
            )
            .keyed_children(keys, move |key| {
                let mounts_item = mounts_inner.clone();
                component(move |cx| {
                    mounts_item.borrow_mut().push(key);
                    let counter = cx.signal(key * 10);
                    let label =
                        cx.signal(solor::SharedString::from(format!("k{key}:{}", key * 10)));
                    div()
                        .w(px(40.0))
                        .h(px(30.0))
                        .role(Role::Button)
                        .label(label)
                        .on_click(move |cx| {
                            let next = *cx.read(counter)? + 1;
                            cx.set(counter, next)?;
                            cx.set(label, format!("k{key}:{next}").into())
                        })
                })
            })
            .child(
                div()
                    .w(px(30.0))
                    .h(px(30.0))
                    .role(Role::Button)
                    .label("tail"),
            )
    }))?;

    accept(&mut ui, view, 400.0, 100.0)?;
    assert_eq!(*mounts.borrow(), vec![1, 2, 3]);

    // Click item 2 (located at x=30 + 40 + 20 = 90) to increment its internal signal from 20 -> 21.
    let p = mouse(90.0, 15.0);
    ui.dispatch_pointer(view, PointerInput::Down(p, PointerButton::Primary))?;
    ui.dispatch_pointer(view, PointerInput::Up(p, PointerButton::Primary))?;
    accept(&mut ui, view, 400.0, 100.0)?;

    assert_eq!(
        labels_by_x(&mut ui, view)?,
        vec![
            ("lead".into(), 0.0),
            ("k1:10".into(), 30.0),
            ("k2:21".into(), 70.0),
            ("k3:30".into(), 110.0),
            ("tail".into(), 150.0),
        ]
    );

    // Reorder [3, 1, 2], remove nothing: mounted count stays [1, 2, 3] (no remount!),
    // item 2 keeps its incremented internal state `21`, and lead/tail stay at edges!
    ui.context().set(keys, vec![3, 1, 2])?;
    accept(&mut ui, view, 400.0, 100.0)?;
    assert_eq!(*mounts.borrow(), vec![1, 2, 3]);
    assert_eq!(
        labels_by_x(&mut ui, view)?,
        vec![
            ("lead".into(), 0.0),
            ("k3:30".into(), 30.0),
            ("k1:10".into(), 70.0),
            ("k2:21".into(), 110.0),
            ("tail".into(), 150.0),
        ]
    );

    // Remove 1 and append 4: only 4 mounts cleanly, lead and tail stay anchored.
    ui.context().set(keys, vec![3, 4, 2])?;
    accept(&mut ui, view, 400.0, 100.0)?;
    assert_eq!(*mounts.borrow(), vec![1, 2, 3, 4]);
    assert_eq!(
        labels_by_x(&mut ui, view)?,
        vec![
            ("lead".into(), 0.0),
            ("k3:30".into(), 30.0),
            ("k4:40".into(), 70.0),
            ("k2:21".into(), 110.0),
            ("tail".into(), 150.0),
        ]
    );

    Ok(())
}

#[test]
fn paint_context_view_bounds_reflects_ancestor_offset() -> Result<()> {
    let mut ui = Ui::new();
    let recorded: Rc<RefCell<Option<SurfaceRect>>> = Rc::new(RefCell::new(None));
    let recorded_clone = recorded.clone();

    let view = ui.mount(component(move |_| {
        let recorded_inner = recorded_clone.clone();
        div()
            .pl(px(16.0))
            .pt(px(12.0))
            .child(div().w(px(120.0)).h(px(36.0)).paint(move |paint_cx| {
                *recorded_inner.borrow_mut() = Some(paint_cx.view_bounds());
                Ok(())
            }))
    }))?;

    accept(&mut ui, view, 300.0, 100.0)?;
    assert_eq!(
        *recorded.borrow(),
        Some(SurfaceRect::new(px(16.0), px(12.0), px(120.0), px(36.0)))
    );

    Ok(())
}
