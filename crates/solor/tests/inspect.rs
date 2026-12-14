//! Integration tests for `solor::inspect` read-only scene inspection and picking.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    InspectorBinding, InspectorNodeKind, InspectorSnapshot, Overlay, OverlayPosition,
    ParentElement, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::{Origin, Size},
    px, rgb,
    semantics::Role,
    text,
};

fn layout_view(ui: &mut Ui, view: ViewId, w: f32, h: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(w),
            height: px(h),
        },
    )?;
    let frame = ui.record_frame(view)?;
    ui.accept_pointer_frame(frame.into_pointer_frame())?;
    Ok(())
}

#[test]
fn inspect_view_captures_box_model_styles_semantics_and_omits_ignored_subtrees() -> Result<()> {
    let mut ui = Ui::new();
    let overlay_open = ui.context().signal(true);

    let view = ui.mount(component(move |_| {
        div()
            .w(px(400.0))
            .h(px(300.0))
            .flex()
            .flex_col()
            .p(px(12.0))
            .gap(px(8.0))
            .debug_name("AppRoot")
            .child(
                div()
                    .debug_name("Card")
                    .m(px(6.0))
                    .border(px(2.0))
                    .border_color(rgb(0x334155))
                    .p(px(10.0))
                    .bg(rgb(0x1e293b))
                    .role(Role::Button)
                    .label("Inspect target")
                    .child(text("Hello Solor").text_size(px(14.0))),
            )
            .child(
                div()
                    .inspector_ignored()
                    .debug_name("IgnoredChrome")
                    .w(px(100.0))
                    .h(px(40.0))
                    .child(text("Must Not Appear")),
            )
            .overlay(
                Overlay::new(overlay_open, || {
                    div()
                        .debug_name("AppModal")
                        .w(px(120.0))
                        .h(px(60.0))
                        .bg(rgb(0xffffff))
                })
                .position(OverlayPosition::Centered)
                .modal(false),
            )
            .overlay(
                Overlay::new(overlay_open, || {
                    div()
                        .inspector_ignored()
                        .debug_name("IgnoredOverlay")
                        .w(px(400.0))
                        .h(px(300.0))
                })
                .position(OverlayPosition::Viewport)
                .modal(false),
            )
    }))?;

    layout_view(&mut ui, view, 400.0, 300.0)?;
    let snap = ui.inspect_view(view)?;

    // Ignored subtree and ignored overlay must be completely omitted.
    assert!(
        snap.nodes
            .iter()
            .all(|n| n.debug_name.as_deref() != Some("IgnoredChrome"))
    );
    assert!(
        snap.nodes
            .iter()
            .all(|n| n.text_preview.as_deref() != Some("Must Not Appear"))
    );
    assert!(
        snap.nodes
            .iter()
            .all(|n| n.debug_name.as_deref() != Some("IgnoredOverlay"))
    );

    // Main content root + non-ignored AppModal overlay are both present.
    assert_eq!(snap.roots.len(), 2);

    let card_matches = snap.search("Card");
    assert_eq!(card_matches.len(), 1);
    let card = &snap.nodes[card_matches[0]];
    assert_eq!(card.kind, InspectorNodeKind::Div);
    assert_eq!(card.semantics.role, Some(Role::Button));
    assert_eq!(card.semantics.label.as_deref(), Some("Inspect target"));
    assert_eq!(card.box_model.margin.top, px(6.0));
    assert_eq!(card.box_model.border.top, px(2.0));
    assert_eq!(card.box_model.padding.top, px(10.0));
    assert_eq!(card.style.background_color, Some(rgb(0x1e293b)));
    assert_eq!(card.style.border_color, Some(rgb(0x334155)));

    let text_matches = snap.search("Hello Solor");
    assert_eq!(text_matches.len(), 1);
    let label_node = &snap.nodes[text_matches[0]];
    assert_eq!(label_node.kind, InspectorNodeKind::Text);
    assert_eq!(label_node.style.text.map(|t| t.font_size), Some(px(14.0)));

    // Picking at the center of the viewport hits the active AppModal overlay above AppRoot.
    let center_pick = snap
        .pick(Origin {
            x: px(200.0),
            y: px(150.0),
        })
        .expect("center hit");
    assert_eq!(
        snap.get(center_pick).and_then(|n| n.debug_name.as_deref()),
        Some("AppModal")
    );

    // Picking on the text inside Card hits the text leaf.
    let text_center = Origin {
        x: px(label_node.bounds.x + label_node.bounds.width * 0.5),
        y: px(label_node.bounds.y + label_node.bounds.height * 0.5),
    };
    assert_eq!(snap.pick(text_center), Some(label_node.id));

    // Search by `#display_id` finds the exact node.
    let by_id = snap.search(&format!("#{}", card.display_id));
    assert_eq!(by_id, vec![card_matches[0]]);

    Ok(())
}

#[test]
fn inspect_pick_respects_overflow_clip_and_binding_stays_idle_when_disabled() -> Result<()> {
    let mut ui = Ui::new();
    let enabled = ui.context().signal(false);
    let snapshot_sig = ui.context().signal(None::<Rc<InspectorSnapshot>>);
    let f12_hits = ui.context().signal(0_usize);

    let view = ui.mount(component(move |_| {
        let binding = InspectorBinding::new(enabled, snapshot_sig).on_key_down(move |ev, cx| {
            if ev.key == Key::F12 {
                let next = *cx.read(f12_hits)? + 1;
                cx.set(f12_hits, next)?;
                let was = *cx.read(enabled)?;
                cx.set(enabled, !was)?;
                return Ok(true);
            }
            Ok(false)
        });
        div()
            .w(px(300.0))
            .h(px(200.0))
            .attach_inspector(binding)
            .child(
                div()
                    .debug_name("ClipBox")
                    .w(px(120.0))
                    .h(px(40.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .debug_name("ClippedChild")
                            .mt(px(80.0))
                            .w(px(100.0))
                            .h(px(30.0)),
                    ),
            )
    }))?;

    // While disabled, layout leaves snapshot as None.
    layout_view(&mut ui, view, 300.0, 200.0)?;
    assert!(ui.context().read(snapshot_sig)?.is_none());

    // F12 view-level interceptor works even when nothing is focused.
    let f12 = KeyEvent {
        state: KeyState::Down,
        repeat: false,
        key: Key::F12,
        modifiers: Modifiers::default(),
    };
    assert!(ui.dispatch_key(view, &f12)?);
    assert_eq!(*ui.context().read(f12_hits)?, 1);
    assert!(*ui.context().read(enabled)?);

    // Next layout synchronously populates the snapshot signal.
    layout_view(&mut ui, view, 300.0, 200.0)?;
    let snap = ui
        .context()
        .read(snapshot_sig)?
        .clone()
        .expect("snapshot populated when enabled");

    // ClippedChild lies at y=80..110 outside ClipBox (y=0..40), so pick must NOT hit it.
    let hit = snap.pick(Origin {
        x: px(50.0),
        y: px(95.0),
    });
    assert_ne!(
        hit.and_then(|id| snap.get(id))
            .and_then(|n| n.debug_name.as_deref()),
        Some("ClippedChild")
    );

    Ok(())
}
