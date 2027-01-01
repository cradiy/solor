//! Shared document lifetime across direct and named icon uses.
use std::sync::Arc;

use anyhow::Result;
use solor::{Draw, Styled, Ui, component, div, layout::Size, px, svg};
use solor_icons::icon_set;

icon_set! {
    mod nav {
        BACK = svg!("../assets/lucide/arrow-left.svg"),
        PREVIOUS = BACK,
    }
}

#[test]
fn aliases_share_a_live_document_across_sizes_and_tints() -> Result<()> {
    let mut ui = Ui::new().with_assets(nav::ASSETS);
    let view = ui.mount(component(|_| {
        div()
            .flex_row()
            .child(svg(nav::PREVIOUS.name()))
            .child(svg(nav::BACK).size(px(16.)).preserve_colors())
            .child(svg("nav/back").size(px(32.)))
    }))?;
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(180.),
            height: px(64.),
        },
    )?;
    let frame = ui.record_frame(view)?;
    let icons: Vec<_> = frame
        .draws()
        .iter()
        .filter_map(|draw| match draw {
            Draw::Svg { asset, tint, .. } => Some((asset, tint.is_some())),
            _ => None,
        })
        .collect();
    let [(a, true), (b, false), (c, true)] = icons[..] else {
        panic!("expected two tinted aliases and one original-color icon");
    };
    assert_eq!(a, b);
    assert_eq!(b, c);
    let tree = Arc::downgrade(a.tree());
    ui.unmount(view)?;
    drop(frame);
    assert!(tree.upgrade().is_none());
    Ok(())
}
