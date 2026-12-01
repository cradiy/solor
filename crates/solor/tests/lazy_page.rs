//! Page factories can attach to the same UI and use its signals on desktop.

#![cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]

use anyhow::Result;
use solor::{IntoElement, Signal, Ui, component, div};
use std::{
    cell::Cell,
    future::{Future, IntoFuture},
    pin::pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

#[solor::lazy_page]
fn settings_page(visits: Signal<u32>) -> impl IntoElement {
    component(move |cx| {
        cx.update(visits, |count| *count += 1)
            .expect("the page receives an application-owned signal");
        div()
    })
}

#[test]
fn linked_factory_mounts_into_the_existing_ui() -> Result<()> {
    let mut ui = Ui::new();
    let visits = ui.context().signal(0);
    let mut load = pin!(settings_page(visits).into_future());
    let Poll::Ready(page) = load.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("a linked page must be ready on its first poll");
    };
    assert_eq!(*ui.context().read(visits)?, 0);
    let page = page?;
    ui.mount(component(|_| page))?;
    assert_eq!(*ui.context().read(visits)?, 1);
    Ok(())
}

#[test]
fn selected_page_mounts_without_a_loading_component_in_linked_builds() -> Result<()> {
    let mut ui = Ui::new();
    let selected = ui.context().signal(false);
    let visits = ui.context().signal(0);
    let loading = Rc::new(Cell::new(0));
    let loading_hits = loading.clone();
    ui.mount(component(move |_| {
        div().child_when(selected, move || {
            let loading_hits = loading_hits.clone();
            settings_page(visits).loading(move || {
                loading_hits.set(loading_hits.get() + 1);
                div()
            })
        })
    }))?;
    assert_eq!(*ui.context().read(visits)?, 0);
    for expected in 1..=2 {
        ui.context().set(selected, true)?;
        ui.flush()?;
        assert_eq!(*ui.context().read(visits)?, expected);
        ui.context().set(selected, false)?;
        ui.flush()?;
    }
    assert_eq!(loading.get(), 0);
    Ok(())
}
