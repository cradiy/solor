//! Integration tests for `solor::inspect` read-only scene inspection and picking.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    Edges, InspectorBinding, InspectorNodeKind, InspectorSnapshot, InspectorStyleOverride, Overlay,
    OverlayPosition, ParentElement, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState},
    layout::{FlexDirection, Origin, Size},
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
    let f12 = KeyEvent::new(Key::F12, KeyState::Down);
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

#[test]
fn inspect_live_style_overrides_restore_cleanly_and_capture_source_and_telemetry() -> Result<()> {
    let mut ui = Ui::new();
    let enabled = ui.context().signal(true);
    let snapshot_sig = ui.context().signal(None::<Rc<InspectorSnapshot>>);

    let view = ui.mount(component(move |_| {
        let binding = InspectorBinding::new(enabled, snapshot_sig);
        div()
            .w(px(320.0))
            .h(px(200.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .debug_name("FlexHost")
            .attach_inspector(binding)
            .child(
                div()
                    .debug_name("TargetBox")
                    .w(px(100.0))
                    .h(px(30.0))
                    .p(px(4.0))
                    .bg(rgb(0x112233))
                    .child(text("Live")),
            )
    }))?;

    layout_view(&mut ui, view, 320.0, 200.0)?;
    let initial = ui.inspect_view(view)?;

    // Debug builds capture `#[track_caller]` source locations searchable by file name.
    #[cfg(debug_assertions)]
    {
        let by_file = initial.search("inspect.rs");
        assert!(
            !by_file.is_empty(),
            "expected debug source_location to include inspect.rs"
        );
    }
    assert!(initial.frame_stats.draw_count > 0);
    assert!(!initial.flashed_layout.is_empty());

    let host_id = initial.nodes[initial.search("FlexHost")[0]].id;
    let box_id = initial.nodes[initial.search("TargetBox")[0]].id;

    // Apply live overrides to both container (flex_direction + gap) and child (width, padding, opacity, bg, visible).
    ui.set_inspector_override(
        view,
        host_id,
        InspectorStyleOverride {
            flex_direction: Some(FlexDirection::Row),
            gap: Some(px(20.0)),
            ..Default::default()
        },
    )?;
    ui.set_inspector_override(
        view,
        box_id,
        InspectorStyleOverride {
            width: Some(px(180.0).into()),
            padding: Some(Edges::all(px(12.0))),
            border_width: Some(Edges::all(px(2.0))),
            border_color: Some(Some(rgb(0x22c55e))),
            border_radius: Some(solor::style::Corners::all(px(10.0))),
            overflow_clip: Some((true, true)),
            flex_shrink: Some(1.0),
            opacity: Some(0.5),
            background: Some(Some(rgb(0xef4444))),
            ..Default::default()
        },
    )?;
    layout_view(&mut ui, view, 320.0, 200.0)?;

    let edited = ui.inspect_view(view)?;
    let host_edited = edited.get(host_id).expect("host");
    let box_edited = edited.get(box_id).expect("box");
    assert_eq!(
        host_edited.style.flex.map(|f| (f.direction, f.gap)),
        Some((FlexDirection::Row, px(20.0)))
    );
    assert!((box_edited.bounds.width - 180.0).abs() < 0.2);
    assert_eq!(box_edited.box_model.padding.top, px(12.0));
    assert_eq!(box_edited.box_model.border.top, px(2.0));
    assert_eq!(box_edited.style.border_color, Some(rgb(0x22c55e)));
    assert_eq!(box_edited.style.corner_radii.top_left, px(10.0));
    assert!(box_edited.style.overflow_x_clip && box_edited.style.overflow_y_clip);
    assert!((box_edited.style.flex_shrink - 1.0).abs() < 1e-3);
    assert!((box_edited.style.opacity - 0.5).abs() < 1e-3);
    assert_eq!(box_edited.style.background_color, Some(rgb(0xef4444)));

    // Hide the target box via live visibility override.
    ui.set_inspector_override(
        view,
        box_id,
        InspectorStyleOverride {
            visible: Some(false),
            ..Default::default()
        },
    )?;
    layout_view(&mut ui, view, 320.0, 200.0)?;
    assert!(!ui.inspect_view(view)?.get(box_id).expect("box").visible);

    // Clear all overrides -> exact original values restored!
    ui.clear_inspector_overrides(view)?;
    layout_view(&mut ui, view, 320.0, 200.0)?;
    let restored = ui.inspect_view(view)?;
    let host_restored = restored.get(host_id).expect("host");
    let box_restored = restored.get(box_id).expect("box");
    assert_eq!(
        host_restored.style.flex.map(|f| (f.direction, f.gap)),
        Some((FlexDirection::Column, px(4.0)))
    );
    assert!((box_restored.bounds.width - 100.0).abs() < 0.2);
    assert_eq!(box_restored.box_model.padding.top, px(4.0));
    assert_eq!(box_restored.box_model.border.top, px(0.0));
    assert_eq!(box_restored.style.border_color, None);
    assert_eq!(box_restored.style.corner_radii.top_left, px(0.0));
    assert!(!box_restored.style.overflow_x_clip && !box_restored.style.overflow_y_clip);
    assert!((box_restored.style.flex_shrink - 0.0).abs() < 1e-3);
    assert!((box_restored.style.opacity - 1.0).abs() < 1e-3);
    assert_eq!(box_restored.style.background_color, Some(rgb(0x112233)));
    assert!(box_restored.visible);

    Ok(())
}

#[test]
fn inspect_tracks_signals_writes_subscribers_and_filters_ignored() -> Result<()> {
    let mut ui = Ui::new();
    let enabled = ui.context().signal(true);
    let snapshot_sig = ui.context().signal(None::<Rc<InspectorSnapshot>>);
    let counter = ui.context().signal(0_u32);
    let inspector_only = ui.context().signal(0_u64);

    let view = ui.mount(component(move |cx| {
        let label = cx
            .derived(move |r| Ok(solor::SharedString::from(format!("n={}", r.read(counter)?))))
            .expect("derived label");
        div()
            .w(px(300.0))
            .h(px(200.0))
            .attach_inspector(InspectorBinding::new(enabled, snapshot_sig))
            .child(text(label))
            .child(
                div()
                    .inspector_ignored()
                    .child(text(solor::style::Property::from_signal(
                        inspector_only,
                        |v| solor::SharedString::from(v.to_string()),
                    ))),
            )
    }))?;

    // Initial layout: counter & label appear, inspector_only + enabled + snapshot_sig are filtered out.
    layout_view(&mut ui, view, 300.0, 200.0)?;
    let snap1 = ui
        .context()
        .read(snapshot_sig)?
        .clone()
        .expect("initial snapshot");
    let counter_info = snap1
        .signals
        .iter()
        .find(|s| s.id == counter.id())
        .expect("counter signal tracked");
    assert!(!counter_info.is_derived);
    assert_eq!(counter_info.derived_subscriber_count, 1);
    assert_eq!(counter_info.write_count, 0);
    assert!(!counter_info.changed_last_frame);
    assert!(
        snap1.signals.iter().all(|s| s.id != inspector_only.id()),
        "signals bound exclusively to inspector_ignored subtrees must be excluded"
    );
    assert!(
        snap1.signals.iter().all(|s| s.id != snapshot_sig.id()),
        "InspectorBinding snapshot signal must be excluded"
    );

    // Mutate counter -> next layout captures changed_last_frame = true and write_count = 1.
    ui.context().set(counter, 42)?;
    layout_view(&mut ui, view, 300.0, 200.0)?;
    let snap2 = ui
        .context()
        .read(snapshot_sig)?
        .clone()
        .expect("updated snapshot");
    let counter_after = snap2
        .signals
        .iter()
        .find(|s| s.id == counter.id())
        .expect("counter signal after write");
    assert_eq!(counter_after.write_count, 1);
    assert!(counter_after.changed_last_frame);
    assert!(
        snap2
            .signals
            .iter()
            .any(|s| s.is_derived && s.changed_last_frame && s.write_count == 1),
        "derived label signal must also be marked changed_last_frame"
    );

    // Idle layout with no app writes -> changed_last_frame clears to false.
    layout_view(&mut ui, view, 300.0, 200.0)?;
    let snap3 = ui
        .context()
        .read(snapshot_sig)?
        .clone()
        .expect("idle snapshot");
    let counter_idle = snap3
        .signals
        .iter()
        .find(|s| s.id == counter.id())
        .expect("counter signal idle");
    assert!(!counter_idle.changed_last_frame);
    assert_eq!(counter_idle.write_count, 1);

    Ok(())
}

#[test]
fn idle_inspector_tracks_scroll_focus_and_unbound_signals() -> Result<()> {
    let mut ui = Ui::new();
    let snapshot = ui.context().signal(None::<Rc<InspectorSnapshot>>);
    let counter = ui.context().signal(0_u32);
    let view = ui.mount(component(move |_| {
        div()
            .attach_inspector(InspectorBinding::new(true, snapshot))
            .overflow_y_scroll()
            .focusable()
            .child(div().min_h(px(300.0)))
    }))?;
    let root = ui.root(view)?;
    let settle = |ui: &mut Ui| -> Result<()> {
        for _ in 0..5 {
            layout_view(ui, view, 120.0, 60.0)?;
        }
        Ok(())
    };
    settle(&mut ui)?;
    let offset = Origin {
        x: px(0.),
        y: px(40.),
    };
    assert!(ui.set_scroll_offset(view, root, offset)?);
    layout_view(&mut ui, view, 120.0, 60.0)?;
    let read = |ui: &mut Ui| -> Result<Rc<InspectorSnapshot>> {
        Ok(ui.context().read(snapshot)?.clone().unwrap())
    };
    assert_eq!(
        read(&mut ui)?.get(root).unwrap().style.scroll_offset,
        offset
    );

    settle(&mut ui)?;
    ui.dispatch_key(
        view,
        &KeyEvent::new(solor::keyboard::NamedKey::Tab.into(), KeyState::Down),
    )?;
    layout_view(&mut ui, view, 120.0, 60.0)?;
    assert_eq!(read(&mut ui)?.focused, Some(root));

    settle(&mut ui)?;
    ui.context().set(counter, 1)?;
    for changed in [true, false] {
        layout_view(&mut ui, view, 120.0, 60.0)?;
        let snap = read(&mut ui)?;
        let info = snap.signals.iter().find(|s| s.id == counter.id()).unwrap();
        assert_eq!(info.write_count, 1);
        assert_eq!(info.changed_last_frame, changed);
    }
    Ok(())
}
