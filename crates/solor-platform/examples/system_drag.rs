//! Cross-window native drag-and-drop verification example.
//!
//! Run (`cargo run -p solor-platform --example system_drag`) to test:
//! - Dragging a card across two windows with a live translucent drag-icon preview.
//! - Releasing over another window to transfer the card into it.
//! - Dragging the last card out of a window (`HideWhileNative`) and releasing on the desktop
//!   (`SystemDragEnd::Unaccepted`) to open a new window.
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn main() {
    eprintln!("system_drag example requires Wayland, Windows or macOS.");
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
fn main() -> anyhow::Result<()> {
    desktop::run()
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
mod desktop {
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
        rc::Rc,
        task::{Poll, Waker},
    };

    use solor::{
        Fill, Rgba, SharedString, Signal, Styled, Ui, component, div,
        layout::{Origin, Size},
        pointer::PointerId,
        px, rgb, text,
    };
    use solor_platform::{
        Application, DragSourceWindowPolicy, SystemDragEnd, SystemDragEvent, SystemDragOptions,
        SystemDragResponse, SystemDragSession, WindowHandle, WindowOptions, current_platform,
    };

    const CARD_WIDTH: f32 = 220.0;
    const CARD_HEIGHT: f32 = 52.0;
    const DRAG_THRESHOLD_PX: f32 = 6.0;

    #[derive(Clone, Debug, PartialEq)]
    struct Card {
        id: u64,
        title: SharedString,
        accent: Rgba,
    }

    fn all_demo_cards() -> [Card; 4] {
        [
            Card {
                id: 1,
                title: "Motion".into(),
                accent: rgb(0x8b5cf6),
            },
            Card {
                id: 2,
                title: "Renderer".into(),
                accent: rgb(0x06b6d4),
            },
            Card {
                id: 3,
                title: "Workspace".into(),
                accent: rgb(0x22c55e),
            },
            Card {
                id: 4,
                title: "Details".into(),
                accent: rgb(0xf59e0b),
            },
        ]
    }

    #[derive(Clone)]
    struct WindowEntry {
        handle: WindowHandle,
        cards: Vec<Card>,
        hover_accepting: bool,
        dirty: bool,
        waker: Option<Waker>,
    }

    #[derive(Clone, Copy)]
    struct Press {
        pointer: PointerId,
        start: Origin,
        hotspot: Origin,
    }

    #[derive(Default)]
    struct DragHub {
        session: Option<SystemDragSession>,
        next_window_num: u64,
        windows: HashMap<usize, WindowEntry>,
    }

    impl DragHub {
        fn dragging(&self) -> bool {
            self.session
                .as_ref()
                .is_some_and(SystemDragSession::is_active)
        }

        fn notify(&mut self, key: usize) {
            if let Some(entry) = self.windows.get_mut(&key) {
                entry.dirty = true;
                if let Some(waker) = entry.waker.take() {
                    waker.wake();
                }
            }
        }

        fn close_if_empty(&mut self, key: usize) {
            if let Some(entry) = self.windows.get(&key)
                && entry.cards.is_empty()
            {
                let handle = entry.handle.clone();
                self.windows.remove(&key);
                handle.close();
            }
        }
    }

    fn key_for_handle(hub: &DragHub, target: &WindowHandle) -> Option<usize> {
        hub.windows
            .iter()
            .find(|(_, entry)| &entry.handle == target)
            .map(|(&key, _)| key)
    }

    fn handle_key(handle: &WindowHandle, hub: &Rc<RefCell<DragHub>>) -> usize {
        if let Some(key) = key_for_handle(&hub.borrow(), handle) {
            return key;
        }
        let mut state = hub.borrow_mut();
        state.next_window_num += 1;
        state.next_window_num as usize
    }

    fn open_card_window(
        app: &Application,
        hub: &Rc<RefCell<DragHub>>,
        title: &str,
        initial_cards: Vec<Card>,
    ) -> anyhow::Result<WindowHandle> {
        let options = WindowOptions::new(title)
            .app_id("solor.system_drag.demo")
            .size(px(360.0), px(340.0));
        let app_clone = app.clone();
        let hub_clone = hub.clone();

        app.open_window_with(options, Ui::new(), move |handle| {
            let key = handle_key(&handle, &hub_clone);
            hub_clone.borrow_mut().windows.insert(
                key,
                WindowEntry {
                    handle: handle.clone(),
                    cards: initial_cards.clone(),
                    hover_accepting: false,
                    dirty: true,
                    waker: None,
                },
            );

            let app_ui = app_clone.clone();
            let hub_ui = hub_clone.clone();
            let win_handle = handle.clone();
            component(move |cx| {
                let bg_signal = cx.signal(Fill::from(rgb(0xf4f6f9)));
                let border_color_signal = cx.signal(rgb(0xdbe2ea));
                let header_signal = cx.signal(SharedString::from(format!(
                    "Window #{key} ({} cards)",
                    initial_cards.len()
                )));
                let card_signals: Vec<(Card, Signal<bool>)> = all_demo_cards()
                    .into_iter()
                    .map(|card| {
                        let visible = initial_cards.iter().any(|c| c.id == card.id);
                        (card, cx.signal(visible))
                    })
                    .collect();

                let press_state = Rc::new(Cell::new(None::<Press>));

                // Register drop target handler tied to this mounted view lifetime.
                {
                    let hub_drag = hub_ui.clone();
                    win_handle
                        .set_system_drag_handler(move |event| {
                            let mut state = hub_drag.borrow_mut();
                            let Some(entry) = state.windows.get_mut(&key) else {
                                return SystemDragResponse::reject();
                            };
                            match event {
                                SystemDragEvent::Enter { source, .. }
                                | SystemDragEvent::Move { source, .. } => {
                                    let accept = source != entry.handle;
                                    if entry.hover_accepting != accept {
                                        entry.hover_accepting = accept;
                                        state.notify(key);
                                    }
                                    SystemDragResponse { accept }
                                }
                                SystemDragEvent::Leave { .. } => {
                                    if entry.hover_accepting {
                                        entry.hover_accepting = false;
                                        state.notify(key);
                                    }
                                    SystemDragResponse::reject()
                                }
                                SystemDragEvent::Drop { source, .. } => {
                                    let accept = source != entry.handle;
                                    entry.hover_accepting = false;
                                    state.notify(key);
                                    SystemDragResponse { accept }
                                }
                            }
                        })
                        .bind_to(cx);
                }

                // Sync shared hub mutations back into this view's reactive signals.
                {
                    let hub_sync = hub_ui.clone();
                    let sync_cards = card_signals.clone();
                    cx.spawn(move |async_cx| async move {
                        loop {
                            let next = std::future::poll_fn(|task_cx| {
                                let mut state = hub_sync.borrow_mut();
                                let Some(entry) = state.windows.get_mut(&key) else {
                                    return Poll::Ready(None);
                                };
                                if entry.dirty {
                                    entry.dirty = false;
                                    Poll::Ready(Some((entry.cards.clone(), entry.hover_accepting)))
                                } else {
                                    entry.waker = Some(task_cx.waker().clone());
                                    Poll::Pending
                                }
                            })
                            .await;
                            let Some((cards, hover_accepting)) = next else {
                                break;
                            };
                            let bg = Fill::from(if hover_accepting {
                                rgb(0xe8f2ff)
                            } else {
                                rgb(0xf4f6f9)
                            });
                            let border = if hover_accepting {
                                rgb(0x2563eb)
                            } else {
                                rgb(0xdbe2ea)
                            };
                            let header = SharedString::from(format!(
                                "Window #{key} ({} cards)",
                                cards.len()
                            ));
                            if async_cx.set(bg_signal, bg).is_err()
                                || async_cx.set(border_color_signal, border).is_err()
                                || async_cx.set(header_signal, header).is_err()
                            {
                                break;
                            }
                            for (card, sig) in &sync_cards {
                                let visible = cards.iter().any(|c| c.id == card.id);
                                if async_cx.set(*sig, visible).is_err() {
                                    break;
                                }
                            }
                        }
                        Ok(())
                    })
                    .detach();
                }

                let mut root = div()
                    .w_full()
                    .h_full()
                    .p(px(20.0))
                    .gap(px(10.0))
                    .flex()
                    .flex_col()
                    .bg(bg_signal)
                    .border(px(2.0))
                    .border_color(border_color_signal)
                    .child(
                        text(header_signal)
                            .text_size(px(15.0))
                            .font_weight(600)
                            .text_color(rgb(0x1e293b)),
                    )
                    .child(
                        text("Drag any card to the other window to merge, or outside to detach.")
                            .text_size(px(12.0))
                            .text_color(rgb(0x64748b)),
                    );

                for (card, present_sig) in card_signals {
                    let press_state = press_state.clone();
                    let app_move = app_ui.clone();
                    let hub_move = hub_ui.clone();
                    let source_win = win_handle.clone();

                    root = root.child_when(present_sig, move || {
                        let card = card.clone();
                        let drag_card = card.clone();
                        let press_state_down = press_state.clone();
                        let press_state_move = press_state.clone();
                        let press_state_up = press_state.clone();
                        let press_state_cancel = press_state.clone();
                        let hub_down = hub_move.clone();
                        let app_move = app_move.clone();
                        let hub_move = hub_move.clone();
                        let source_win = source_win.clone();

                        div()
                            .w(px(CARD_WIDTH))
                            .h(px(CARD_HEIGHT))
                            .px(px(14.0))
                            .rounded(px(10.0))
                            .bg(rgb(0xffffff))
                            .border(px(1.0))
                            .border_color(rgb(0xe2e8f0))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(10.0))
                            .cursor_grab()
                            .on_pointer_down(move |event, cx| {
                                if event.is_primary_action()
                                    && press_state_down.get().is_none()
                                    && !hub_down.borrow().dragging()
                                {
                                    cx.capture_pointer();
                                    press_state_down.set(Some(Press {
                                        pointer: event.pointer_id(),
                                        start: event.sample.position,
                                        hotspot: event.local_position(),
                                    }));
                                }
                                Ok(())
                            })
                            .on_pointer_move(move |event, _| {
                                let Some(Press {
                                    pointer,
                                    start,
                                    hotspot,
                                }) = press_state_move.get()
                                else {
                                    return Ok(());
                                };
                                if event.pointer_id() != pointer {
                                    return Ok(());
                                }
                                let dx = (event.sample.position.x - start.x).get();
                                let dy = (event.sample.position.y - start.y).get();
                                if dx.hypot(dy) < DRAG_THRESHOLD_PX {
                                    return Ok(());
                                }
                                press_state_move.take();
                                if hub_move.borrow().dragging() {
                                    return Ok(());
                                }

                                let only_card = hub_move
                                    .borrow()
                                    .windows
                                    .get(&key)
                                    .is_some_and(|e| e.cards.len() <= 1);
                                let policy = if only_card {
                                    DragSourceWindowPolicy::HideWhileNative
                                } else {
                                    DragSourceWindowPolicy::KeepVisible
                                };

                                let icon_card = drag_card.clone();
                                let icon_ui = Ui::new();
                                let icon_view = component(move |_| {
                                    div()
                                        .w(px(CARD_WIDTH))
                                        .h(px(CARD_HEIGHT))
                                        .px(px(14.0))
                                        .rounded(px(10.0))
                                        .bg(Rgba::new(24, 30, 44, 235))
                                        .border(px(1.5))
                                        .border_color(icon_card.accent)
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(12.0))
                                                .h(px(12.0))
                                                .rounded(px(6.0))
                                                .bg(icon_card.accent),
                                        )
                                        .child(
                                            text(icon_card.title.clone())
                                                .text_size(px(14.0))
                                                .font_weight(600)
                                                .text_color(rgb(0xffffff)),
                                        )
                                });

                                let hub_end = hub_move.clone();
                                let app_end = app_move.clone();
                                let moved_card = drag_card.clone();
                                let source_title = moved_card.title.clone();
                                let clamped_hotspot = Origin {
                                    x: px(hotspot.x.get().clamp(0.0, CARD_WIDTH)),
                                    y: px(hotspot.y.get().clamp(0.0, CARD_HEIGHT)),
                                };
                                let options = SystemDragOptions::new()
                                    .source_window(policy)
                                    .icon_size(Size {
                                        width: px(CARD_WIDTH),
                                        height: px(CARD_HEIGHT),
                                    })
                                    .icon_hotspot(clamped_hotspot);

                                let session = app_move.start_system_drag(
                                    &source_win,
                                    options,
                                    Some((icon_ui, icon_view)),
                                    move |end| match end {
                                        SystemDragEnd::Dropped { target, .. } => {
                                            let target_key =
                                                key_for_handle(&hub_end.borrow(), &target);
                                            if let Some(target_key) = target_key
                                                && target_key != key
                                            {
                                                let mut state = hub_end.borrow_mut();
                                                if let Some(src) = state.windows.get_mut(&key) {
                                                    src.cards.retain(|c| c.id != moved_card.id);
                                                    state.notify(key);
                                                }
                                                if let Some(dst) =
                                                    state.windows.get_mut(&target_key)
                                                {
                                                    dst.cards.push(moved_card);
                                                    dst.hover_accepting = false;
                                                    state.notify(target_key);
                                                }
                                                state.close_if_empty(key);
                                            }
                                        }
                                        SystemDragEnd::Unaccepted => {
                                            let mut remove_source = false;
                                            {
                                                let mut state = hub_end.borrow_mut();
                                                if let Some(src) = state.windows.get_mut(&key) {
                                                    src.cards.retain(|c| c.id != moved_card.id);
                                                    remove_source = src.cards.is_empty();
                                                    state.notify(key);
                                                }
                                            }
                                            let _ = open_card_window(
                                                &app_end,
                                                &hub_end,
                                                source_title.as_ref(),
                                                vec![moved_card],
                                            );
                                            if remove_source {
                                                hub_end.borrow_mut().close_if_empty(key);
                                            }
                                        }
                                        SystemDragEnd::Cancelled => {
                                            eprintln!("drag cancelled for card {}", moved_card.id);
                                        }
                                    },
                                )?;
                                hub_move.borrow_mut().session = Some(session);
                                Ok(())
                            })
                            .on_pointer_up(move |event, _| {
                                if event.is_primary_action()
                                    && press_state_up
                                        .get()
                                        .is_some_and(|p| p.pointer == event.pointer_id())
                                {
                                    press_state_up.take();
                                }
                                Ok(())
                            })
                            .on_pointer_cancel(move |id, _| {
                                if press_state_cancel.get().is_some_and(|p| p.pointer == id) {
                                    press_state_cancel.take();
                                }
                                Ok(())
                            })
                            .child(
                                div()
                                    .w(px(10.0))
                                    .h(px(10.0))
                                    .rounded(px(5.0))
                                    .bg(card.accent),
                            )
                            .child(
                                text(card.title)
                                    .text_size(px(14.0))
                                    .font_weight(500)
                                    .text_color(rgb(0x0f172a)),
                            )
                    });
                }

                root
            })
        })
    }

    pub fn run() -> anyhow::Result<()> {
        current_platform()?.run(|app| {
            let hub = Rc::new(RefCell::new(DragHub::default()));
            let [motion, renderer, workspace, details] = all_demo_cards();
            open_card_window(&app, &hub, "Drag Source", vec![motion, renderer, workspace])?;
            open_card_window(&app, &hub, "Drop Target", vec![details])?;
            Ok(())
        })
    }
}
