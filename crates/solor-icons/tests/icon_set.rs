//! Standalone icons and shared SVG documents.
use std::sync::Arc;

use anyhow::Result;
use solor::{Draw, Ink, Styled, Ui, component, div, layout::Size, px, rgb, svg};
use solor_icons::{BuiltinIcon, icon, icon_set};

icon_set! {
    mod nav {
        BACK = svg!("back.svg"),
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
            .child(icon(nav::BACK).size(px(16.)).preserve_colors())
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

#[test]
fn standalone_icons_follow_size_and_inherited_foreground() -> Result<()> {
    let mut ui = Ui::new();
    let size = ui.context().signal(px(20.));
    let color = ui.context().signal(rgb(0x4477cc));
    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .text_color(color)
            .child(icon(BuiltinIcon::SidebarLeft).size(size))
            .child(icon(nav::BACK).size(size))
    }))?;
    for (side, fg) in [(20., 0x4477cc), (20., 0x74cc88), (32., 0x74cc88)] {
        ui.context().set(size, px(side))?;
        ui.context().set(color, rgb(fg))?;
        ui.flush()?;
        ui.layout(
            view,
            Size {
                width: px(120.),
                height: px(48.),
            },
        )?;
        let frame = ui.record_frame(view)?;
        let [
            Draw::Polyline { ink, .. },
            Draw::Svg {
                origin, size, tint, ..
            },
        ] = frame.draws()
        else {
            panic!("expected a sidebar and a tinted SVG");
        };
        assert_eq!(ink, &Ink::Solid(rgb(fg)));
        assert_eq!(tint.as_ref(), Some(ink));
        assert_eq!(origin.x, px(side));
        assert_eq!((size.width, size.height), (px(side), px(side)));
    }
    Ok(())
}
