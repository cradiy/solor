//! Retained navigation across layout and system Back.
use anyhow::Result;
use solor::{
    BackEdge, BackEvent, IntoElement, ListScrollHandle, ScrollAlignment, Styled, Ui, ViewId,
    component, div,
    layout::{Origin, Size},
    pointer::{PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px, uniform_list,
};
use std::{cell::RefCell, rc::Rc};

fn submit(ui: &mut Ui, view: ViewId) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(240.),
            height: px(200.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.into_pointer_frame())
}

#[test]
fn back_restores_the_list_and_its_click_targets() -> Result<()> {
    let mut ui = Ui::new();
    let stack = ui.context().navigation_stack(None::<usize>);
    let handle = ListScrollHandle::new();
    let list = handle.clone();
    let view = ui.mount(component(move |_| {
        stack.host(move |route| match *route {
            None => uniform_list(100_000usize, px(20.), move |index| {
                div()
                    .h(px(20.))
                    .on_click(move |cx| stack.push(Some(index), cx))
            })
            .scroll_handle(&list)
            .flex_1()
            .into_element(),
            Some(_) => div()
                .flex_1()
                .on_click(move |cx| stack.pop(cx))
                .into_element(),
        })
    }))?;
    submit(&mut ui, view)?;
    assert!(!ui.handles_back(view)?);
    handle.scroll_to(414, ScrollAlignment::Top);
    submit(&mut ui, view)?;
    let position = handle.position().unwrap();
    assert_eq!(position.viewport_height, px(200.));
    assert_eq!(position.first_visible_index, 414);
    let click = |ui: &mut Ui| -> Result<()> {
        let p = PointerSample {
            id: PointerId(1),
            kind: PointerKind::Touch,
            position: Origin {
                x: px(50.),
                y: px(10.),
            },
            modifiers: Default::default(),
        };
        ui.dispatch_pointer(view, PointerInput::Down(p, PointerButton::Primary))?;
        ui.dispatch_pointer(view, PointerInput::Up(p, PointerButton::Primary))?;
        submit(ui, view)
    };
    click(&mut ui)?;
    assert_eq!(*stack.current(&ui.context())?, Some(414));
    assert!(ui.dispatch_back(view, BackEvent::Committed)?);
    submit(&mut ui, view)?;
    assert_eq!(handle.position(), Some(position));
    click(&mut ui)?;
    assert_eq!(*stack.current(&ui.context())?, Some(414));
    click(&mut ui)?;
    assert_eq!(*stack.current(&ui.context())?, None);
    assert!(!ui.dispatch_back(view, BackEvent::Committed)?);
    Ok(())
}

#[test]
fn same_route_has_distinct_state_and_stale_back_cannot_pop_a_replacement() -> Result<()> {
    let mut ui = Ui::new();
    let stack = ui.context().navigation_stack("home");
    let mounts = Rc::new(RefCell::new(Vec::new()));
    let pages = mounts.clone();
    let view = ui.mount(component(move |_| {
        stack.host(move |_| {
            let pages = pages.clone();
            component(move |cx| {
                pages.borrow_mut().push(cx.signal(0));
                div()
            })
        })
    }))?;
    submit(&mut ui, view)?;
    for _ in 0..2 {
        stack.push("detail", &mut ui.context())?;
        submit(&mut ui, view)?;
    }
    let first = mounts.borrow()[1];
    let second = mounts.borrow()[2];
    ui.context().set(first, 42)?;
    let start = BackEvent::Started {
        edge: Some(BackEdge::Left),
    };
    ui.dispatch_back(view, start)?;
    ui.dispatch_back(view, BackEvent::Cancelled)?;
    assert_eq!(*ui.context().read(second)?, 0);
    ui.dispatch_back(view, start)?;
    stack.replace("other", &mut ui.context())?;
    submit(&mut ui, view)?;
    assert!(ui.context().read(second).is_err());
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert_eq!(*stack.current(&ui.context())?, "other");
    ui.dispatch_back(view, BackEvent::Committed)?;
    submit(&mut ui, view)?;
    assert_eq!(*ui.context().read(first)?, 42);
    assert_eq!(mounts.borrow().len(), 4);
    stack.pop_to_root(&mut ui.context())?;
    submit(&mut ui, view)?;
    assert!(ui.context().read(first).is_err());
    assert!(!ui.handles_back(view)?);
    Ok(())
}
