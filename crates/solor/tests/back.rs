//! System Back ownership across interactive previews and mounted page changes.

use anyhow::Result;
use solor::{BackEdge, BackEvent, Overlay, ParentElement, Ui, component, div};

const START: BackEvent = BackEvent::Started {
    edge: Some(BackEdge::Right),
};

#[test]
fn cancelled_preview_preserves_the_page_and_button_commit_releases_back() -> Result<()> {
    let mut ui = Ui::new();
    let enabled = ui.context().signal(true);
    let events = ui.context().signal(Vec::new());
    let view = ui.mount(component(move |_| {
        div().on_back(enabled, move |event, cx| {
            cx.update(events, |log| log.push(event))?;
            if event == BackEvent::Committed {
                cx.set(enabled, false)?;
            }
            Ok(())
        })
    }))?;
    let sequence = [
        START,
        BackEvent::Progress { progress: 0.8 },
        BackEvent::Progress { progress: 0.1 },
        BackEvent::Cancelled,
    ];
    for event in sequence {
        assert!(ui.dispatch_back(view, event)?);
    }
    assert_eq!(ui.context().read(events)?.as_slice(), sequence);
    assert!(ui.handles_back(view)?);
    assert!(ui.dispatch_back(view, BackEvent::Committed)?);
    assert!(!ui.handles_back(view)?);
    assert!(!ui.dispatch_back(view, BackEvent::Committed)?);
    assert_eq!(ui.context().read(events)?.len(), sequence.len() + 1);
    Ok(())
}

#[test]
fn back_never_transfers_a_preview_to_an_overlay_or_underlying_page() -> Result<()> {
    let mut ui = Ui::new();
    let open = ui.context().signal(false);
    let mounted = ui.context().signal(true);
    let events = ui.context().signal(Vec::new());
    let view = ui.mount(component(move |_| {
        div()
            .on_back(true, move |e, cx| {
                cx.update(events, |log| log.push(("parent", e)))
            })
            .child_when(mounted, move || {
                div().on_back(true, move |e, cx| {
                    cx.update(events, |log| log.push(("child", e)))
                })
            })
            .overlay(
                Overlay::new(open, div)
                    .modal(true)
                    .dismiss_on_escape(true)
                    .on_dismiss(move |cx| cx.set(open, false)),
            )
    }))?;
    ui.dispatch_back(view, START)?;
    ui.context().set(open, true)?;
    ui.dispatch_back(view, BackEvent::Progress { progress: 0.3 })?;
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert!(*ui.context().read(open)?);
    assert_eq!(
        ui.context().read(events)?.as_slice(),
        [("child", START), ("child", BackEvent::Cancelled)]
    );
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert!(!*ui.context().read(open)?);
    ui.dispatch_back(view, START)?;
    ui.context().set(mounted, false)?;
    assert!(ui.dispatch_back(view, BackEvent::Committed)?);
    assert_eq!(ui.context().read(events)?.len(), 3);
    ui.dispatch_back(view, BackEvent::Committed)?;
    assert_eq!(
        ui.context().read(events)?.last(),
        Some(&("parent", BackEvent::Committed))
    );
    Ok(())
}
