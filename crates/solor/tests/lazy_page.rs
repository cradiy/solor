//! Page factories can attach to the same UI and use its signals on desktop.

#![cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]

use anyhow::Result;
use solor::{IntoElement, Signal, Ui, component, div};
use std::{
    future::Future,
    pin::pin,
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
    let mut load = pin!(settings_page(visits));
    let Poll::Ready(page) = load.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("a linked page must be ready on its first poll");
    };
    assert_eq!(*ui.context().read(visits)?, 0);
    let page = page?;
    ui.mount(component(|_| page))?;
    assert_eq!(*ui.context().read(visits)?, 1);
    Ok(())
}
