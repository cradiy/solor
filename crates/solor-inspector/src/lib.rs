//! Web-DevTools-style in-view UI inspector for Solor applications.
//!
//! Wrap any Solor root view in [`InspectorHost::new`] to add zero-overhead-when-closed
//! inspection triggered by `F12` / `Ctrl+Shift+I` (toggle panel) and `Ctrl+Shift+C`
//! (interactive Pick Element mode with Chrome-style 4-color box model highlight).
mod details;
mod overlay;
mod palette;
mod state;
mod tree_view;

use std::{cell::RefCell, rc::Rc};

use anyhow::Result;
use solor::{
    AnyElement, Context, Element, InspectorBinding, IntoElement, ParentElement, Render,
    SharedString, Signal, Styled, component, div, element,
    keyboard::{Key, KeyEvent},
    layout::{
        LayoutContext, LayoutNode, LayoutOutput, MeasureContext, Metrics, Origin, Query, Size,
    },
    pointer::PointerId,
    px,
    style::{Cursor, FlexDirection, Property},
    text,
};
use solor_widgets::TextInput;

pub use palette::InspectorPalette;
pub use state::{InspectorController, InspectorDock};

type OnControllerFn = Box<dyn FnOnce(InspectorController, &mut Context<'_>) -> Result<()>>;

/// Wraps an application root element with a docked Web-DevTools-style inspector.
///
/// When closed, neither the panel nor the highlight overlay mounts, and Solor's core
/// inspection pass performs zero per-frame work.
pub struct InspectorHost {
    content: AnyElement,
    default_open: bool,
    default_dock: InspectorDock,
    default_dark: bool,
    custom_palette: Option<InspectorPalette>,
    on_controller: Option<OnControllerFn>,
}

impl InspectorHost {
    /// Wraps `content` in an inspector host (closed by default; press `F12` or `Ctrl+Shift+I`).
    pub fn new(content: impl IntoElement) -> Self {
        Self {
            content: content.into_element(),
            default_open: false,
            default_dock: InspectorDock::Right,
            default_dark: true,
            custom_palette: None,
            on_controller: None,
        }
    }

    /// Sets whether the inspector panel starts open (`false` by default).
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Sets the initial dock edge (`Right` by default).
    pub fn default_dock(mut self, dock: InspectorDock) -> Self {
        self.default_dock = dock;
        self
    }

    /// Sets whether the built-in DevTools palette starts in dark mode (`true` by default).
    pub fn default_dark(mut self, dark: bool) -> Self {
        self.default_dark = dark;
        self
    }

    /// Overrides the built-in dark/light DevTools chrome palette with a custom palette.
    pub fn palette(mut self, palette: InspectorPalette) -> Self {
        self.custom_palette = Some(palette);
        self
    }

    /// Receives the live [`InspectorController`] during mount so the application or tests can
    /// open, close, pick, or select nodes programmatically.
    pub fn on_controller(
        mut self,
        callback: impl FnOnce(InspectorController, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_controller = Some(Box::new(callback));
        self
    }
}

fn is_toggle_inspector_shortcut(event: &KeyEvent) -> bool {
    if event.key == Key::F12
        && !event.modifiers.control
        && !event.modifiers.alt
        && !event.modifiers.meta
    {
        return true;
    }
    if let Key::Character(ch) = &event.key
        && ch.eq_ignore_ascii_case(&'i')
    {
        let ctrl_shift = event.modifiers.control && event.modifiers.shift && !event.modifiers.alt;
        let cmd_alt = event.modifiers.meta && event.modifiers.alt && !event.modifiers.control;
        return ctrl_shift || cmd_alt;
    }
    false
}

fn is_pick_element_shortcut(event: &KeyEvent) -> bool {
    if let Key::Character(ch) = &event.key
        && ch.eq_ignore_ascii_case(&'c')
    {
        let primary = event.modifiers.control || event.modifiers.meta;
        return primary && event.modifiers.shift && !event.modifiers.alt;
    }
    false
}

/// Layout slot that passes its exact assigned bounds directly to the wrapped application root,
/// matching Solor's root `ViewportHost` behavior regardless of whether the app declares `h_full()`.
#[derive(Default)]
struct ViewportSlot;

impl LayoutNode for ViewportSlot {
    fn measure(
        &mut self,
        cx: &mut MeasureContext<'_, '_>,
        query: Query,
    ) -> solor::layout::Result<Metrics> {
        if cx.child_count() == 0 {
            return Ok(Metrics {
                size: Size::default(),
                baseline: None,
            });
        }
        cx.measure_child(0, query)
    }

    fn layout(
        &mut self,
        cx: &mut LayoutContext<'_, '_>,
        assigned: Size,
    ) -> solor::layout::Result<LayoutOutput> {
        if cx.child_count() > 0 {
            cx.layout_child(0, assigned)?;
            cx.place_child(0, Origin::default())?;
        }
        Ok(LayoutOutput {
            baseline: None,
            content: assigned,
        })
    }

    fn inspect(
        &self,
        _inline_width: Option<solor::Pixels>,
    ) -> Option<solor::inspect::LayoutInspectInfo> {
        Some(solor::inspect::LayoutInspectInfo {
            kind: solor::InspectorNodeKind::Div,
            ..Default::default()
        })
    }
}

impl Element for ViewportSlot {}

impl Render for InspectorHost {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let ctrl = InspectorController::new(
            cx,
            self.default_open,
            self.default_dock,
            self.default_dark,
            self.custom_palette,
        );
        if let Some(cb) = self.on_controller {
            let _ = cb(ctrl.clone(), cx);
        }

        let key_ctrl = ctrl.clone();
        let binding = InspectorBinding::new(ctrl.open, ctrl.snapshot)
            .with_overrides(ctrl.overrides)
            .on_key_down(move |event, cx| {
                if is_toggle_inspector_shortcut(event) {
                    key_ctrl.toggle(cx)?;
                    return Ok(true);
                }
                if is_pick_element_shortcut(event) {
                    let next = !*cx.read(key_ctrl.picking)?;
                    key_ctrl.set_picking(cx, next)?;
                    return Ok(true);
                }
                if event.key == Key::Escape && *cx.read(key_ctrl.picking)? {
                    key_ctrl.set_picking(cx, false)?;
                    return Ok(true);
                }
                Ok(false)
            });

        let root_direction = cx
            .derived({
                let dock = ctrl.dock;
                move |r| {
                    Ok(match *r.read(dock)? {
                        InspectorDock::Right => FlexDirection::Row,
                        InspectorDock::Bottom => FlexDirection::Column,
                    })
                }
            })
            .expect("inspector host flex direction");

        let panel_ctrl = ctrl.clone();
        let splitter_ctrl = ctrl.clone();
        let open_sig = ctrl.open;

        div()
            .w_full()
            .h_full()
            .flex()
            .items_stretch()
            .flex_direction(Property::from_signal(root_direction, |d| *d))
            .attach_inspector(binding)
            .child(
                element(ViewportSlot)
                    .debug_name("Viewport")
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .child(self.content),
            )
            .child_when(open_sig, move || resize_handle(splitter_ctrl.clone()))
            .child_when(open_sig, move || inspector_panel(panel_ctrl.clone()))
            .overlay(overlay::highlight_overlay(ctrl.clone()))
            .overlay(overlay::pick_capture_overlay(ctrl))
    }
}

#[derive(Clone, Copy)]
struct DragResize {
    pointer: PointerId,
    start_pos: f32,
    start_extent: f32,
    dock: InspectorDock,
}

fn resize_handle(ctrl: InspectorController) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let palette = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| ctrl.palette_in(r)
            })
            .expect("splitter palette");
        let hovered = cx.signal(false);
        let drag: Rc<RefCell<Option<DragResize>>> = Rc::new(RefCell::new(None));

        let bar_bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                Ok(if *r.read(hovered)? {
                    p.accent
                } else {
                    p.border
                })
            })
            .expect("splitter bg");

        let dock = ctrl.dock;
        let down_drag = Rc::clone(&drag);
        let move_drag = Rc::clone(&drag);
        let up_drag = Rc::clone(&drag);
        let cancel_drag = Rc::clone(&drag);
        let down_ctrl = ctrl.clone();
        let move_ctrl = ctrl.clone();

        div()
            .inspector_ignored()
            .flex_shrink(0.0)
            .bind_style(dock, true, |d, s| match d {
                InspectorDock::Right => s.w(px(4.0)).h_full().cursor(Cursor::EwResize),
                InspectorDock::Bottom => s.w_full().h(px(4.0)).cursor(Cursor::NsResize),
            })
            .bg(bar_bg)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |event, cx| {
                if !event.is_primary_action() {
                    return Ok(());
                }
                cx.capture_pointer();
                let cur_dock = *cx.read(down_ctrl.dock)?;
                let start_pos = match cur_dock {
                    InspectorDock::Right => event.sample.position.x.get(),
                    InspectorDock::Bottom => event.sample.position.y.get(),
                };
                *down_drag.borrow_mut() = Some(DragResize {
                    pointer: event.pointer_id(),
                    start_pos,
                    start_extent: *cx.read(down_ctrl.panel_extent)?,
                    dock: cur_dock,
                });
                Ok(())
            })
            .on_pointer_move(move |event, cx| {
                let Some(state) = *move_drag.borrow() else {
                    return Ok(());
                };
                if state.pointer != event.pointer_id() {
                    return Ok(());
                }
                let (cur_pos, max_extent) = match state.dock {
                    InspectorDock::Right => {
                        let vp = cx
                            .read(move_ctrl.snapshot)?
                            .as_ref()
                            .map_or(1000.0, |s| s.viewport.width.get());
                        (event.sample.position.x.get(), (vp * 0.78).max(280.0))
                    }
                    InspectorDock::Bottom => {
                        let vp = cx
                            .read(move_ctrl.snapshot)?
                            .as_ref()
                            .map_or(700.0, |s| s.viewport.height.get());
                        (event.sample.position.y.get(), (vp * 0.78).max(180.0))
                    }
                };
                let delta = state.start_pos - cur_pos;
                let min_extent = match state.dock {
                    InspectorDock::Right => 260.0,
                    InspectorDock::Bottom => 160.0,
                };
                let next = (state.start_extent + delta).clamp(min_extent, max_extent);
                cx.set(move_ctrl.panel_extent, next)
            })
            .on_pointer_up(move |event, _| {
                let mut guard = up_drag.borrow_mut();
                if guard.is_some_and(|d| d.pointer == event.pointer_id()) {
                    *guard = None;
                }
                Ok(())
            })
            .on_pointer_cancel(move |pointer_id, _| {
                let mut guard = cancel_drag.borrow_mut();
                if guard.is_some_and(|d| d.pointer == pointer_id) {
                    *guard = None;
                }
                Ok(())
            })
    })
}

fn inspector_panel(ctrl: InspectorController) -> impl IntoElement {
    component(move |cx: &mut Context<'_>| {
        let palette = cx
            .derived({
                let ctrl = ctrl.clone();
                move |r| ctrl.palette_in(r)
            })
            .expect("inspector panel palette");

        let panel_dims = cx
            .derived({
                let dock = ctrl.dock;
                let extent = ctrl.panel_extent;
                move |r| Ok((*r.read(dock)?, *r.read(extent)?))
            })
            .expect("inspector panel dims");

        let body_direction = cx
            .derived({
                let dock = ctrl.dock;
                move |r| {
                    Ok(match *r.read(dock)? {
                        InspectorDock::Right => FlexDirection::Column,
                        InspectorDock::Bottom => FlexDirection::Row,
                    })
                }
            })
            .expect("inspector body direction");

        let toolbar = inspector_toolbar(ctrl.clone(), palette, cx);
        let elements = tree_view::elements_pane(ctrl.clone(), palette, cx);
        let details_view = details::details_pane(ctrl.clone(), palette, cx);

        let details_box = div()
            .inspector_ignored()
            .flex_shrink(0.0)
            .bind_style(panel_dims, true, |(dock, _), s| match dock {
                InspectorDock::Right => s.w_full().h(px(270.0)).border_t(px(1.0)),
                InspectorDock::Bottom => s.w(px(300.0)).h_full().border_l(px(1.0)),
            })
            .bind_style(palette, false, |p, s| s.border_color(p.border))
            .child(details_view);

        div()
            .inspector_ignored()
            .flex_shrink(0.0)
            .flex()
            .flex_col()
            .overflow_hidden()
            .bind_style(panel_dims, true, |(dock, extent), s| match dock {
                InspectorDock::Right => s.w(px(*extent)).h_full(),
                InspectorDock::Bottom => s.w_full().h(px(*extent)),
            })
            .bind_style(palette, false, |p, s| s.bg(p.surface))
            .child(toolbar)
            .child(
                div()
                    .inspector_ignored()
                    .flex_1()
                    .min_w(px(0.0))
                    .min_h(px(0.0))
                    .flex()
                    .flex_direction(Property::from_signal(body_direction, |d| *d))
                    .child(elements)
                    .child(details_box),
            )
    })
}

fn toolbar_button(
    label: impl Into<Property<SharedString>>,
    active: Option<Signal<bool>>,
    palette: Signal<InspectorPalette>,
    on_click: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> impl IntoElement {
    let label_prop: Property<SharedString> = label.into();
    component(move |cx: &mut Context<'_>| {
        let hovered = cx.signal(false);
        let bg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if active.is_some_and(|sig| r.read(sig).ok().copied().unwrap_or(false)) {
                    Ok(p.accent)
                } else if *r.read(hovered)? {
                    Ok(p.surface_elevated)
                } else {
                    Ok(solor::Rgba::new(0, 0, 0, 0))
                }
            })
            .expect("toolbar button bg");
        let fg = cx
            .derived(move |r| {
                let p = *r.read(palette)?;
                if active.is_some_and(|sig| r.read(sig).ok().copied().unwrap_or(false)) {
                    Ok(p.on_accent)
                } else {
                    Ok(p.text)
                }
            })
            .expect("toolbar button fg");

        div()
            .inspector_ignored()
            .h(px(22.0))
            .px(px(7.0))
            .rounded(px(4.0))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink(0.0)
            .cursor(Cursor::Pointer)
            .bg(bg)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_pointer_down(move |event, cx| {
                if event.is_primary_action() {
                    on_click(cx)?;
                }
                Ok(())
            })
            .child(
                text(label_prop)
                    .text_size(px(11.0))
                    .line_height(px(14.0))
                    .whitespace_nowrap()
                    .text_color(fg),
            )
    })
}

fn inspector_toolbar(
    ctrl: InspectorController,
    palette: Signal<InspectorPalette>,
    cx: &mut Context<'_>,
) -> impl IntoElement + 'static {
    let dock_label = cx
        .derived({
            let dock = ctrl.dock;
            move |r| {
                Ok(match *r.read(dock)? {
                    InspectorDock::Right => SharedString::from_static("Bottom"),
                    InspectorDock::Bottom => SharedString::from_static("Right"),
                })
            }
        })
        .expect("dock button label");

    let theme_label = cx
        .derived({
            let dark = ctrl.dark;
            move |r| {
                Ok(if *r.read(dark)? {
                    SharedString::from_static("Light")
                } else {
                    SharedString::from_static("Dark")
                })
            }
        })
        .expect("theme button label");

    let match_summary = cx
        .derived({
            let ctrl = ctrl.clone();
            move |r| {
                let query = r.read(ctrl.search_input)?.text();
                if query.trim().is_empty() {
                    return Ok(SharedString::from_static(""));
                }
                let count = r
                    .read(ctrl.snapshot)?
                    .as_ref()
                    .map_or(0, |snap| snap.search(query).len());
                if count == 0 {
                    Ok(SharedString::from_static("0"))
                } else {
                    let cur = (*r.read(ctrl.match_cursor)? % count) + 1;
                    Ok(SharedString::from(format!("{cur}/{count}")))
                }
            }
        })
        .expect("search match summary");

    let has_query = cx
        .derived({
            let search = ctrl.search_input;
            move |r| Ok(!r.read(search)?.text().trim().is_empty())
        })
        .expect("has search query");

    let pick_ctrl = ctrl.clone();
    let layout_flash_ctrl = ctrl.clone();
    let paint_flash_ctrl = ctrl.clone();
    let expand_ctrl = ctrl.clone();
    let collapse_ctrl = ctrl.clone();
    let dock_ctrl = ctrl.clone();
    let theme_ctrl = ctrl.clone();
    let close_ctrl = ctrl.clone();
    let prev_ctrl = ctrl.clone();
    let next_ctrl = ctrl.clone();

    let top_row = div()
        .inspector_ignored()
        .w_full()
        .h(px(30.0))
        .px(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(4.0))
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .child(toolbar_button(
                    "Pick",
                    Some(ctrl.picking),
                    palette,
                    move |cx| {
                        let next = !*cx.read(pick_ctrl.picking)?;
                        pick_ctrl.set_picking(cx, next)
                    },
                ))
                .child(
                    text("Elements")
                        .text_size(px(11.5))
                        .font_weight(600)
                        .line_height(px(15.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, |p, s| s.text_color(p.text)),
                )
                .child(toolbar_button(
                    "Layout",
                    Some(ctrl.flash_layout),
                    palette,
                    move |cx| {
                        let next = !*cx.read(layout_flash_ctrl.flash_layout)?;
                        layout_flash_ctrl.set_flash_layout(cx, next)
                    },
                ))
                .child(toolbar_button(
                    "Paint",
                    Some(ctrl.flash_paint),
                    palette,
                    move |cx| {
                        let next = !*cx.read(paint_flash_ctrl.flash_paint)?;
                        paint_flash_ctrl.set_flash_paint(cx, next)
                    },
                )),
        )
        .child(
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(toolbar_button("+", None, palette, move |cx| {
                    expand_ctrl.expand_all(cx)
                }))
                .child(toolbar_button("-", None, palette, move |cx| {
                    collapse_ctrl.collapse_all(cx)
                }))
                .child(toolbar_button(
                    Property::from_signal(dock_label, Clone::clone),
                    None,
                    palette,
                    move |cx| {
                        let next = match *cx.read(dock_ctrl.dock)? {
                            InspectorDock::Right => InspectorDock::Bottom,
                            InspectorDock::Bottom => InspectorDock::Right,
                        };
                        dock_ctrl.set_dock(cx, next)
                    },
                ))
                .child(toolbar_button(
                    Property::from_signal(theme_label, Clone::clone),
                    None,
                    palette,
                    move |cx| {
                        let next = !*cx.read(theme_ctrl.dark)?;
                        cx.set(theme_ctrl.dark, next)
                    },
                ))
                .child(toolbar_button("×", None, palette, move |cx| {
                    close_ctrl.close(cx)
                })),
        );

    let search_input = TextInput::new(ctrl.search_input)
        .placeholder("Filter by tag, #id, role, name, or text…")
        .accessible_label("Filter elements")
        .style_with_cx(move |s, state, r| {
            let p = *r.read(palette)?;
            s.width = solor::percent(100.0);
            s.height = px(24.0).into();
            s.min_width = px(60.0).into();
            s.font_size = px(11.0);
            s.line_height = px(15.0);
            s.padding = solor::Edges {
                top: px(0.0),
                right: px(6.0),
                bottom: px(0.0),
                left: px(6.0),
            };
            s.bg = solor::Fill::Solid(p.surface);
            s.text_color = p.text;
            s.placeholder_color = p.muted;
            s.caret_color = p.accent;
            s.border_width = px(1.0);
            s.border_fill = solor::Fill::Solid(if state.focused { p.accent } else { p.border });
            s.radius = solor::style::Corners::all(px(4.0));
            Ok(())
        });

    let search_row = div()
        .inspector_ignored()
        .w_full()
        .h(px(30.0))
        .px(px(6.0))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .border_b(px(1.0))
        .bind_style(palette, false, |p, s| s.bg(p.chrome).border_color(p.border))
        .child(
            div()
                .inspector_ignored()
                .flex_1()
                .min_w(px(0.0))
                .child(search_input),
        )
        .child_when(has_query, move || {
            let prev_ctrl = prev_ctrl.clone();
            let next_ctrl = next_ctrl.clone();
            div()
                .inspector_ignored()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .child(
                    text(Property::from_signal(match_summary, Clone::clone))
                        .text_size(px(10.5))
                        .line_height(px(14.0))
                        .whitespace_nowrap()
                        .bind_style(palette, false, |p, s| s.text_color(p.muted)),
                )
                .child(toolbar_button("↑", None, palette, move |cx| {
                    prev_ctrl.step_search_match(cx, -1)
                }))
                .child(toolbar_button("↓", None, palette, move |cx| {
                    next_ctrl.step_search_match(cx, 1)
                }))
        });

    div()
        .inspector_ignored()
        .w_full()
        .flex_shrink(0.0)
        .flex()
        .flex_col()
        .child(top_row)
        .child(search_row)
}
