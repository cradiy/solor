//! Multi-window Chrome-style browser tabs composing `TitleBar`, `TabStrip`,
//! and Wayland native cross-window drag-and-drop.
//!
//! Run on Linux/Wayland with:
//! `cargo run -p solor-widgets --example chrome_tabs`
//!
//! Supported interactions:
//! - Drag tabs horizontally to reorder with critically damped spring animations.
//! - Pin/unpin tabs (`pinned` partition stays isolated on the leading edge).
//! - Drag empty space to the right of `+` to move the window; drag top 4px edge to resize.
//! - Toggle Light / Dark theme live and open additional browser windows.
//! - On Linux/Wayland: pull a tab vertically out of the strip to detach via native
//!   drag-and-drop into another window's strip (with live gap preview) or drop onto
//!   the desktop to open a new browser window.
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    task::{Poll, Waker},
};

use anyhow::Result;
use solor::{
    Pixels, Rgba, SharedString, Signal, Styled, Ui, component, div, px, rgb,
    style::{Background, BorderStyle, Property},
    text,
};
#[cfg(target_os = "linux")]
use solor::{
    layout::{Origin, Size},
    style::BoxShadow,
};
#[cfg(target_os = "linux")]
use solor_neutral::NeutralPalette;
use solor_neutral::NeutralTheme;
use solor_platform::{
    Application, SystemDragEvent, SystemDragResponse, WindowHandle, WindowOptions, current_platform,
};
#[cfg(target_os = "linux")]
use solor_platform::{DragSourceWindowPolicy, SystemDragEnd, SystemDragOptions};
#[cfg(target_os = "linux")]
use solor_widgets::TabDetachRequest;
use solor_widgets::{
    Button, ControlSize, TabDetachOutcome, TabItem, TabStrip, TabStripHandle, ThemePalette,
    TitleBar, WidgetThemeRuntime, provide_widget_theme,
};

const PALETTE: [u32; 6] = [0x3b82f6, 0x8b5cf6, 0x06b6d4, 0x22c55e, 0xf59e0b, 0xec4899];

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("derived palette color")
}

#[cfg(target_os = "linux")]
#[derive(Clone)]
struct ActiveNativeTabDrag {
    tab: TabItem,
    tab_width: Pixels,
    source_key: usize,
    origin_index: usize,
    origin_active: Option<SharedString>,
    removed_from_source: bool,
}

#[cfg(not(target_os = "linux"))]
#[derive(Clone)]
struct ActiveNativeTabDrag {
    tab: TabItem,
    tab_width: Pixels,
}

struct WindowEntry {
    handle: WindowHandle,
    strip_handle: TabStripHandle,
    tabs: Vec<TabItem>,
    active: Option<SharedString>,
    dark_mode: bool,
    dirty: bool,
    waker: Option<Waker>,
}

#[derive(Default)]
struct WorkspaceHub {
    next_window_id: usize,
    next_tab_num: u64,
    windows: HashMap<usize, WindowEntry>,
    active_drag: Option<ActiveNativeTabDrag>,
    pending_drop_index: Option<usize>,
}

impl WorkspaceHub {
    fn allocate_tab(
        &mut self,
        title: impl Into<SharedString>,
        subtitle: impl Into<SharedString>,
        pinned: bool,
    ) -> TabItem {
        self.next_tab_num += 1;
        let n = self.next_tab_num;
        let color = rgb(PALETTE[(n as usize) % PALETTE.len()]);
        TabItem::new(format!("tab-{n}"), title)
            .subtitle(subtitle)
            .accent(color)
            .pinned(pinned)
    }

    fn notify(&mut self, key: usize) {
        if let Some(entry) = self.windows.get_mut(&key) {
            entry.dirty = true;
            if let Some(waker) = entry.waker.take() {
                waker.wake();
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn clear_all_external_hovers(&mut self) {
        for entry in self.windows.values() {
            entry.strip_handle.set_external_hover(None);
        }
    }

    #[cfg(target_os = "linux")]
    fn key_for_handle(&self, target: &WindowHandle) -> Option<usize> {
        self.windows
            .iter()
            .find(|(_, entry)| &entry.handle == target)
            .map(|(&key, _)| key)
    }

    fn close_if_empty(&mut self, key: usize) {
        if let Some(entry) = self.windows.get(&key)
            && entry.tabs.is_empty()
        {
            let handle = entry.handle.clone();
            self.windows.remove(&key);
            handle.close();
        }
    }

    fn ensure_valid_active(entry: &mut WindowEntry) {
        let valid = entry
            .active
            .as_ref()
            .is_some_and(|id| entry.tabs.iter().any(|t| &t.id == id));
        if !valid {
            entry.active = entry.tabs.first().map(|t| t.id.clone());
        }
    }
}

fn clamp_partition_insert_index(tabs: &[TabItem], raw_index: usize, pinned: bool) -> usize {
    let pinned_count = tabs.iter().filter(|t| t.pinned).count();
    if pinned {
        raw_index.min(pinned_count)
    } else {
        raw_index.clamp(pinned_count, tabs.len())
    }
}

fn reorder_vec_preserving_partitions(tabs: &mut Vec<TabItem>, from: usize, to: usize) {
    if from >= tabs.len() || to >= tabs.len() || from == to {
        return;
    }
    let pinned_count = tabs.iter().filter(|t| t.pinned).count();
    let is_pinned = tabs[from].pinned;
    let clamped_to = if is_pinned {
        to.min(pinned_count.saturating_sub(1))
    } else {
        to.clamp(pinned_count, tabs.len().saturating_sub(1))
    };
    if clamped_to != from {
        let item = tabs.remove(from);
        tabs.insert(clamped_to, item);
    }
}

fn open_browser_window(
    app: &Application,
    hub: &Rc<RefCell<WorkspaceHub>>,
    title: &str,
    initial_tabs: Vec<TabItem>,
    initial_dark: bool,
) -> Result<WindowHandle> {
    let options = WindowOptions::new(title)
        .app_id("solor.widgets.chrome_tabs")
        .without_decorations()
        .size(px(920.0), px(580.0))
        .min_size(px(460.0), px(320.0));

    let app_clone = app.clone();
    let hub_clone = Rc::clone(hub);

    app.open_window_with(options, Ui::new(), move |win_handle| {
        let key = {
            let mut state = hub_clone.borrow_mut();
            state.next_window_id += 1;
            let k = state.next_window_id;
            let initial_active = initial_tabs.first().map(|t| t.id.clone());
            state.windows.insert(
                k,
                WindowEntry {
                    handle: win_handle.clone(),
                    strip_handle: TabStripHandle::new(),
                    tabs: initial_tabs.clone(),
                    active: initial_active,
                    dark_mode: initial_dark,
                    dirty: false,
                    waker: None,
                },
            );
            k
        };

        let strip_handle = hub_clone
            .borrow()
            .windows
            .get(&key)
            .expect("inserted window entry")
            .strip_handle
            .clone();

        let app_ui = app_clone.clone();
        let hub_ui = Rc::clone(&hub_clone);
        let handle_ui = win_handle.clone();

        component(move |cx| {
            let runtime = WidgetThemeRuntime::new(
                cx,
                if initial_dark {
                    NeutralTheme::dark()
                } else {
                    NeutralTheme::light()
                },
            );
            let dark_mode = cx.signal(initial_dark);

            let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
            let surface_bg = palette_color(runtime, |p| p.surface, cx);
            let raised_bg = palette_color(runtime, |p| p.surface_raised, cx);
            let fg_col = palette_color(runtime, |p| p.foreground, cx);
            let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);
            let border_col = palette_color(runtime, |p| p.divider, cx);

            let initial_active = initial_tabs.first().map(|t| t.id.clone());
            let tabs_sig = cx.signal(initial_tabs.clone());
            let active_sig = cx.signal(initial_active);

            // Sync hub mutations back into this window's signals.
            {
                let hub_sync = Rc::clone(&hub_ui);
                cx.spawn(move |async_cx| async move {
                    loop {
                        let next = std::future::poll_fn(|task_cx| {
                            let mut guard = hub_sync.borrow_mut();
                            let Some(entry) = guard.windows.get_mut(&key) else {
                                return Poll::Ready(None);
                            };
                            if entry.dirty {
                                entry.dirty = false;
                                Poll::Ready(Some((entry.tabs.clone(), entry.active.clone())))
                            } else {
                                entry.waker = Some(task_cx.waker().clone());
                                Poll::Pending
                            }
                        })
                        .await;
                        let Some((next_tabs, next_active)) = next else {
                            break;
                        };
                        if async_cx.set(tabs_sig, next_tabs).is_err()
                            || async_cx.set(active_sig, next_active).is_err()
                        {
                            break;
                        }
                    }
                    Ok(())
                })
                .detach();
            }

            // Register native cross-window drop target handler tied to this mounted view.
            {
                let hub_drop = Rc::clone(&hub_ui);
                handle_ui
                    .set_system_drag_handler(move |event| {
                        let mut guard = hub_drop.borrow_mut();
                        let Some(active_drag) = guard.active_drag.clone() else {
                            return SystemDragResponse::reject();
                        };
                        let drag_item = active_drag.tab;
                        let drag_w = active_drag.tab_width;
                        let Some(entry) = guard.windows.get(&key) else {
                            return SystemDragResponse::reject();
                        };
                        let is_other_window = |src: &WindowHandle| src != &entry.handle;
                        match event {
                            SystemDragEvent::Enter {
                                source, position, ..
                            }
                            | SystemDragEvent::Move {
                                source, position, ..
                            } => {
                                let over_strip =
                                    entry.strip_handle.contains_view_point(position, px(14.0));
                                entry.strip_handle.set_external_hover_view_x(
                                    over_strip.then_some(position.x),
                                    Some(drag_w),
                                    drag_item.pinned,
                                );
                                SystemDragResponse {
                                    accept: is_other_window(&source) || over_strip,
                                }
                            }
                            SystemDragEvent::Leave { .. } => {
                                entry.strip_handle.set_external_hover(None);
                                SystemDragResponse::reject()
                            }
                            SystemDragEvent::Drop {
                                source, position, ..
                            } => {
                                let over_strip =
                                    entry.strip_handle.contains_view_point(position, px(14.0));
                                let accept = is_other_window(&source) || over_strip;
                                let drop_idx = if over_strip {
                                    entry
                                        .strip_handle
                                        .insertion_index_for_view_x(position.x, drag_item.pinned)
                                } else {
                                    None
                                };
                                entry.strip_handle.set_external_hover(None);
                                if accept {
                                    guard.pending_drop_index = drop_idx;
                                }
                                SystemDragResponse { accept }
                            }
                        }
                    })
                    .bind_to(cx);
            }

            let active_item_sig = cx
                .derived(move |r| {
                    let list = r.read(tabs_sig)?;
                    let active = r.read(active_sig)?;
                    Ok(active
                        .as_ref()
                        .and_then(|id| list.iter().find(|t| &t.id == id).cloned())
                        .or_else(|| list.first().cloned()))
                })
                .expect("active item signal");

            let tab_strip = {
                let hub_sel = Rc::clone(&hub_ui);
                let hub_close = Rc::clone(&hub_ui);
                let hub_reorder = Rc::clone(&hub_ui);
                let hub_add = Rc::clone(&hub_ui);
                let hub_detach = Rc::clone(&hub_ui);
                let app_detach = app_ui.clone();
                let source_win = handle_ui.clone();
                let _ = (&app_detach, &source_win);

                TabStrip::new(tabs_sig)
                    .active(active_sig)
                    .handle(&strip_handle)
                    .h(px(42.0))
                    .style_with(|s| {
                        s.tab_height = px(34.0);
                        s.preview_width = px(264.0);
                    })
                    .render_preview(move |item, _| {
                        let accent = item.accent.unwrap_or(rgb(0x3b82f6));
                        let preview_tint = Rgba::new(accent.red, accent.green, accent.blue, 26);
                        let badge_tint = Rgba::new(accent.red, accent.green, accent.blue, 54);

                        let mut header = div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(10.0))
                            .gap(px(3.0))
                            .flex()
                            .flex_col()
                            .child(
                                text(item.title.clone())
                                    .text_size(px(13.5))
                                    .font_weight(600)
                                    .text_color(Property::from_signal(fg_col, |&c| c)),
                            );
                        if let Some(sub) = item.subtitle.clone() {
                            header = header.child(
                                text(sub)
                                    .text_size(px(12.0))
                                    .text_color(Property::from_signal(muted_col, |&c| c)),
                            );
                        }

                        let thumbnail = div()
                            .w_full()
                            .h(px(126.0))
                            .p(px(10.0))
                            .rounded_b(px(11.0))
                            .overflow_hidden()
                            .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                            .border_t(px(1.0))
                            .border_top_style(BorderStyle::Solid)
                            .border_top_color(Property::from_signal(border_col, |&c| c))
                            .child(
                                div()
                                    .w_full()
                                    .h_full()
                                    .p(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(preview_tint)
                                    .border(px(1.0))
                                    .border_solid()
                                    .border_color(Property::from_signal(border_col, |&c| c))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .w(px(64.0))
                                                    .h(px(6.0))
                                                    .rounded(px(3.0))
                                                    .bg(Property::from_signal(surface_bg, |&c| {
                                                        Background::from(c)
                                                    })),
                                            )
                                            .child(
                                                div()
                                                    .w(px(22.0))
                                                    .h(px(6.0))
                                                    .rounded(px(3.0))
                                                    .bg(Property::from_signal(surface_bg, |&c| {
                                                        Background::from(c)
                                                    })),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(34.0))
                                            .h(px(34.0))
                                            .rounded(px(10.0))
                                            .bg(badge_tint)
                                            .border(px(1.0))
                                            .border_color(accent)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(
                                                div()
                                                    .w(px(12.0))
                                                    .h(px(12.0))
                                                    .rounded(px(6.0))
                                                    .bg(accent),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(120.0))
                                            .h(px(6.0))
                                            .rounded(px(3.0))
                                            .bg(Property::from_signal(raised_bg, |&c| {
                                                Background::from(c)
                                            })),
                                    ),
                            );

                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .child(header)
                            .child(thumbnail)
                    })
                    .on_select(move |id, _| {
                        let mut guard = hub_sel.borrow_mut();
                        if let Some(entry) = guard.windows.get_mut(&key) {
                            entry.active = Some(id.clone());
                            guard.notify(key);
                        }
                        Ok(())
                    })
                    .on_close(move |id, _| {
                        let mut guard = hub_close.borrow_mut();
                        if let Some(entry) = guard.windows.get_mut(&key) {
                            entry.tabs.retain(|t| t.id != *id);
                            WorkspaceHub::ensure_valid_active(entry);
                            guard.notify(key);
                        }
                        guard.close_if_empty(key);
                        Ok(())
                    })
                    .on_reorder(move |from, to, _| {
                        let mut guard = hub_reorder.borrow_mut();
                        if let Some(entry) = guard.windows.get_mut(&key) {
                            reorder_vec_preserving_partitions(&mut entry.tabs, from, to);
                            guard.notify(key);
                        }
                        Ok(())
                    })
                    .on_add(move |_| {
                        let mut guard = hub_add.borrow_mut();
                        let count = guard.windows.get(&key).map_or(1, |e| e.tabs.len() + 1);
                        let item = guard.allocate_tab(
                            format!("New Tab {count}"),
                            format!("newtab.solor.dev/{count}"),
                            false,
                        );
                        let new_id = item.id.clone();
                        if let Some(entry) = guard.windows.get_mut(&key) {
                            entry.tabs.push(item);
                            entry.active = Some(new_id);
                            guard.notify(key);
                        }
                        Ok(())
                    })
                    .on_detach_drag(move |req, _| {
                        #[cfg(target_os = "linux")]
                        {
                            start_native_tab_drag(&app_detach, &hub_detach, key, &source_win, req)
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            let _ = (&hub_detach, req);
                            Ok(TabDetachOutcome::KeepLocal)
                        }
                    })
            };

            let title_bar = TitleBar::new()
                .window(handle_ui.clone())
                .top_resize_edge(true)
                .h(px(42.0))
                .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                .border_b(px(0.0))
                .style_with(|s| s.center_padding_x = px(0.0))
                .center(tab_strip);

            let pin_btn = Button::new(Property::from_signal(active_item_sig, |item| {
                SharedString::from(if item.as_ref().is_some_and(|t| t.pinned) {
                    "Unpin Tab"
                } else {
                    "Pin Tab"
                })
            }))
            .size(ControlSize::Sm)
            .on_press({
                let hub_pin = Rc::clone(&hub_ui);
                move |_| {
                    let mut guard = hub_pin.borrow_mut();
                    if let Some(entry) = guard.windows.get_mut(&key)
                        && let Some(active_id) = entry.active.clone()
                        && let Some(idx) = entry.tabs.iter().position(|t| t.id == active_id)
                    {
                        let mut moved = entry.tabs.remove(idx);
                        moved.pinned = !moved.pinned;
                        let insert_at = clamp_partition_insert_index(
                            &entry.tabs,
                            if moved.pinned { usize::MAX } else { 0 },
                            moved.pinned,
                        );
                        entry.tabs.insert(insert_at, moved);
                        guard.notify(key);
                    }
                    Ok(())
                }
            });

            let theme_btn = Button::new(Property::from_signal(dark_mode, |&is_dark| {
                SharedString::from(if is_dark { "Light Theme" } else { "Dark Theme" })
            }))
            .size(ControlSize::Sm)
            .on_press({
                let hub_theme = Rc::clone(&hub_ui);
                move |cx| {
                    let next = cx.update_in_place(dark_mode, |d| {
                        *d = !*d;
                        *d
                    })?;
                    if let Some(entry) = hub_theme.borrow_mut().windows.get_mut(&key) {
                        entry.dark_mode = next;
                    }
                    runtime.set(
                        cx,
                        if next {
                            NeutralTheme::dark()
                        } else {
                            NeutralTheme::light()
                        },
                    )
                }
            });

            let new_win_btn = Button::new("New Window")
                .size(ControlSize::Sm)
                .on_press({
                    let app_new = app_ui.clone();
                    let hub_new = Rc::clone(&hub_ui);
                    move |cx| {
                        let inherited_dark = *cx.read(dark_mode)?;
                        let tab = hub_new.borrow_mut().allocate_tab(
                            "Fresh Window",
                            "fresh.solor.dev",
                            false,
                        );
                        open_browser_window(
                            &app_new,
                            &hub_new,
                            "Solor Browser",
                            vec![tab],
                            inherited_dark,
                        )?;
                        Ok(())
                    }
                });

            let toolbar = div()
                .w_full()
                .h(px(44.0))
                .px(px(14.0))
                .gap(px(10.0))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                .border_b(px(1.0))
                .border_bottom_style(BorderStyle::Solid)
                .border_bottom_color(Property::from_signal(border_col, |&c| c))
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .w(px(10.0))
                                .h(px(10.0))
                                .rounded(px(5.0))
                                .bg(Property::from_signal(active_item_sig, |item| {
                                    Background::from(
                                        item.as_ref()
                                            .and_then(|t| t.accent)
                                            .unwrap_or(rgb(0x3b82f6)),
                                    )
                                })),
                        )
                        .child(
                            text(Property::from_signal(active_item_sig, |item| {
                                item.as_ref()
                                    .map_or(SharedString::from("No active tab"), |t| t.title.clone())
                            }))
                            .text_size(px(13.5))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(8.0))
                        .child(pin_btn)
                        .child(theme_btn)
                        .child(new_win_btn),
                );

            let content = div()
                .flex_1()
                .w_full()
                .p(px(28.0))
                .gap(px(14.0))
                .flex()
                .flex_col()
                .items_start()
                .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                .child(
                    div()
                        .w_full()
                        .p(px(22.0))
                        .gap(px(10.0))
                        .rounded(px(12.0))
                        .border(px(1.0))
                        .border_solid()
                        .border_color(Property::from_signal(border_col, |&c| c))
                        .bg(Property::from_signal(raised_bg, |&c| Background::from(c)))
                        .flex()
                        .flex_col()
                        .child(
                            text(Property::from_signal(active_item_sig, |item| match item {
                                Some(t) => SharedString::from(format!(
                                    "{} ({})",
                                    t.title,
                                    if t.pinned { "Pinned Tab" } else { "Standard Tab" }
                                )),
                                None => SharedString::from("Empty Window"),
                            }))
                            .text_size(px(20.0))
                            .font_weight(600)
                            .text_color(Property::from_signal(fg_col, |&c| c)),
                        )
                        .child(
                            text(
                                "Drag tabs horizontally to reorder, middle-click or press × to close, \
                                 drag empty titlebar space to move, or on Wayland pull a tab downward out \
                                 of the bar to merge across windows or spawn a new window.",
                            )
                            .text_size(px(13.0))
                            .text_color(Property::from_signal(muted_col, |&c| c)),
                        ),
                );

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    .child(title_bar)
                    .child(toolbar)
                    .child(content),
            )
        })
    })
}

#[cfg(target_os = "linux")]
struct DragIconPalette {
    canvas: Rgba,
    surface: Rgba,
    raised: Rgba,
    fg: Rgba,
    muted: Rgba,
    border: Rgba,
    shadow_color: Rgba,
}

#[cfg(target_os = "linux")]
fn resolve_drag_icon_palette(dark_mode: bool) -> DragIconPalette {
    let palette = if dark_mode {
        NeutralPalette::dark()
    } else {
        NeutralPalette::light()
    };
    DragIconPalette {
        canvas: palette.canvas,
        surface: palette.surface,
        raised: palette.surface_raised,
        fg: palette.foreground,
        muted: palette.foreground_muted,
        border: palette.edge_strong,
        shadow_color: Rgba::new(0, 0, 0, if dark_mode { 150 } else { 52 }),
    }
}

#[cfg(target_os = "linux")]
fn start_native_tab_drag(
    app: &Application,
    hub: &Rc<RefCell<WorkspaceHub>>,
    source_key: usize,
    source_win: &WindowHandle,
    req: TabDetachRequest,
) -> Result<TabDetachOutcome> {
    let tab = req.item.clone();
    let tab_w = req.tab_width.max(px(120.0));
    let preview_w = px(312.0);
    let preview_h = px(196.0);
    let accent = tab.accent.unwrap_or(rgb(0x3b82f6));

    let (source_dark, drag_record) = {
        let mut guard = hub.borrow_mut();
        let (dark, origin_index, origin_active, removed_from_source) =
            if let Some(src) = guard.windows.get_mut(&source_key) {
                let dark = src.dark_mode;
                let origin_index = src
                    .tabs
                    .iter()
                    .position(|t| t.id == tab.id)
                    .unwrap_or(src.tabs.len());
                let origin_active = src.active.clone();
                let removed = if !req.is_last_tab {
                    src.tabs.retain(|t| t.id != tab.id);
                    WorkspaceHub::ensure_valid_active(src);
                    true
                } else {
                    false
                };
                (dark, origin_index, origin_active, removed)
            } else {
                (false, 0, None, false)
            };
        let drag = ActiveNativeTabDrag {
            tab: tab.clone(),
            tab_width: tab_w,
            source_key,
            origin_index,
            origin_active,
            removed_from_source,
        };
        guard.active_drag = Some(drag.clone());
        guard.pending_drop_index = None;
        if removed_from_source {
            guard.notify(source_key);
        }
        (dark, drag)
    };

    let palette = resolve_drag_icon_palette(source_dark);
    let shadow: Rc<[BoxShadow]> =
        Rc::from([BoxShadow::new(px(0.0), px(6.0), palette.shadow_color).blur(px(14.0))]);

    let icon_title = tab.title.clone();
    let icon_ui = Ui::new();
    let icon_view = component(move |_| {
        let card = div()
            .w_full()
            .h_full()
            .rounded(px(12.0))
            .bg(palette.canvas)
            .border(px(1.5))
            .border_color(palette.border)
            .shadow(Rc::clone(&shadow))
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(
                div()
                    .w_full()
                    .h(px(36.0))
                    .px(px(10.0))
                    .bg(palette.canvas)
                    .flex()
                    .flex_row()
                    .items_end()
                    .child(
                        div()
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded_t(px(8.0))
                            .bg(palette.surface)
                            .border_t(px(1.0))
                            .border_l(px(1.0))
                            .border_r(px(1.0))
                            .border_color(palette.border)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .child(div().w(px(8.0)).h(px(8.0)).rounded(px(4.0)).bg(accent))
                            .child(
                                text(icon_title.clone())
                                    .text_size(px(12.5))
                                    .font_weight(600)
                                    .text_color(palette.fg),
                            ),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(26.0))
                    .px(px(12.0))
                    .bg(palette.surface)
                    .border_b(px(1.0))
                    .border_bottom_style(BorderStyle::Solid)
                    .border_bottom_color(palette.border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(
                        div()
                            .w(px(136.0))
                            .h(px(12.0))
                            .rounded(px(6.0))
                            .bg(palette.raised),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .w_full()
                    .p(px(12.0))
                    .bg(palette.surface)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w_full()
                            .flex_1()
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .border(px(1.0))
                            .border_color(palette.border)
                            .bg(palette.raised)
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(6.0))
                            .child(
                                text(icon_title.clone())
                                    .text_size(px(13.5))
                                    .font_weight(600)
                                    .text_color(palette.fg),
                            )
                            .child(
                                text("Drop onto a tab bar or desktop")
                                    .text_size(px(11.5))
                                    .text_color(palette.muted),
                            ),
                    ),
            );

        div()
            .w(preview_w)
            .h(preview_h)
            .p(px(14.0))
            .bg(Rgba::new(0, 0, 0, 0))
            .child(card)
    });

    let policy = if req.is_last_tab {
        DragSourceWindowPolicy::HideWhileNative
    } else {
        DragSourceWindowPolicy::KeepVisible
    };
    let options = SystemDragOptions::new()
        .source_window(policy)
        .icon_size(Size {
            width: preview_w,
            height: preview_h,
        })
        .icon_hotspot(Origin {
            x: px(preview_w.get() * 0.5),
            y: px(28.0),
        });

    let hub_end = Rc::clone(hub);
    let app_end = app.clone();
    let moved_tab = tab;
    let moved_title = moved_tab.title.clone();

    app.start_system_drag(
        source_win,
        options,
        Some((icon_ui, icon_view)),
        move |end| {
            let drop_index = {
                let mut guard = hub_end.borrow_mut();
                guard.active_drag = None;
                guard.clear_all_external_hovers();
                guard.pending_drop_index.take()
            };

            match end {
                SystemDragEnd::Dropped { target, .. } => {
                    let mut guard = hub_end.borrow_mut();
                    let target_key = guard.key_for_handle(&target);
                    let Some(target_key) = target_key else {
                        return;
                    };
                    if target_key == drag_record.source_key {
                        if let Some(src) = guard.windows.get_mut(&drag_record.source_key) {
                            if drag_record.removed_from_source {
                                let raw = drop_index.unwrap_or(drag_record.origin_index);
                                let insert_at =
                                    clamp_partition_insert_index(&src.tabs, raw, moved_tab.pinned);
                                let id = moved_tab.id.clone();
                                src.tabs.insert(insert_at, moved_tab);
                                src.active = Some(id);
                                guard.notify(drag_record.source_key);
                            } else if let Some(raw_idx) = drop_index
                                && let Some(from_idx) =
                                    src.tabs.iter().position(|t| t.id == moved_tab.id)
                            {
                                let adjusted = if raw_idx > from_idx {
                                    raw_idx.saturating_sub(1)
                                } else {
                                    raw_idx
                                };
                                reorder_vec_preserving_partitions(
                                    &mut src.tabs,
                                    from_idx,
                                    adjusted,
                                );
                                src.active = Some(moved_tab.id);
                                guard.notify(drag_record.source_key);
                            }
                        }
                        return;
                    }

                    if !drag_record.removed_from_source
                        && let Some(src) = guard.windows.get_mut(&drag_record.source_key)
                    {
                        src.tabs.retain(|t| t.id != moved_tab.id);
                        WorkspaceHub::ensure_valid_active(src);
                        guard.notify(drag_record.source_key);
                    }
                    if let Some(dst) = guard.windows.get_mut(&target_key) {
                        let raw = drop_index.unwrap_or(dst.tabs.len());
                        let insert_at =
                            clamp_partition_insert_index(&dst.tabs, raw, moved_tab.pinned);
                        let id = moved_tab.id.clone();
                        dst.tabs.insert(insert_at, moved_tab);
                        dst.active = Some(id);
                        guard.notify(target_key);
                    }
                    guard.close_if_empty(drag_record.source_key);
                }
                SystemDragEnd::Unaccepted => {
                    let is_empty_now = {
                        let mut guard = hub_end.borrow_mut();
                        if !drag_record.removed_from_source
                            && let Some(src) = guard.windows.get_mut(&drag_record.source_key)
                        {
                            src.tabs.retain(|t| t.id != moved_tab.id);
                            WorkspaceHub::ensure_valid_active(src);
                            guard.notify(drag_record.source_key);
                        }
                        guard
                            .windows
                            .get(&drag_record.source_key)
                            .is_some_and(|src| src.tabs.is_empty())
                    };
                    let _ = open_browser_window(
                        &app_end,
                        &hub_end,
                        moved_title.as_ref(),
                        vec![moved_tab],
                        source_dark,
                    );
                    if is_empty_now {
                        hub_end.borrow_mut().close_if_empty(drag_record.source_key);
                    }
                }
                SystemDragEnd::Cancelled => {
                    if drag_record.removed_from_source {
                        let mut guard = hub_end.borrow_mut();
                        if let Some(src) = guard.windows.get_mut(&drag_record.source_key) {
                            let insert_at = clamp_partition_insert_index(
                                &src.tabs,
                                drag_record.origin_index,
                                moved_tab.pinned,
                            );
                            let id = moved_tab.id.clone();
                            src.tabs.insert(insert_at, moved_tab);
                            src.active = drag_record.origin_active.or(Some(id));
                            guard.notify(drag_record.source_key);
                        }
                    }
                }
            }
        },
    )?;

    Ok(TabDetachOutcome::Taken)
}

fn main() -> Result<()> {
    current_platform()?.run(|app| {
        let hub = Rc::new(RefCell::new(WorkspaceHub::default()));
        let win1_tabs = {
            let mut h = hub.borrow_mut();
            vec![
                h.allocate_tab("Home", "home.solor.dev", true),
                h.allocate_tab("Overview", "docs.solor.dev/overview", false),
                h.allocate_tab("Motion", "motion.solor.dev/spring", false),
                h.allocate_tab("Renderer", "gpu.solor.dev/pipeline", false),
            ]
        };
        let win2_tabs = {
            let mut h = hub.borrow_mut();
            vec![
                h.allocate_tab("Workspace", "workspace.solor.dev", false),
                h.allocate_tab("Inspector", "devtools.solor.dev/inspector", false),
            ]
        };

        open_browser_window(&app, &hub, "Solor Browser", win1_tabs, false)?;
        open_browser_window(&app, &hub, "Solor Browser", win2_tabs, false)?;
        Ok(())
    })
}
