//! Integration tests for [`Button`], [`WidgetThemeRuntime`], 4-layer customization, and semantics.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, Fill, FocusHandle, IntoElement, Length, NodeId, Rgba, Styled, Ui, ViewId, color_stop,
    component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::Size,
    linear_gradient,
    pointer::{
        PointerButton::Primary,
        PointerId,
        PointerInput::{Down, Up},
        PointerKind, PointerSample,
    },
    px, rgb,
    semantics::{Role, SemanticAction},
};
use solor_widgets::{
    BuiltinIcon, Button, ButtonSpec, ButtonState, ButtonStyle, ControlSize, IconSource, ThemeMode,
    ThemePalette, WidgetTheme, WidgetThemeRuntime, provide_widget_theme,
};

fn mouse_sample(id: u64, x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(id),
        kind: PointerKind::Mouse,
        position: solor::layout::Origin { x: px(x), y: px(y) },
        modifiers: Modifiers::default(),
    }
}

fn key_event(key: Key, state: KeyState) -> KeyEvent {
    KeyEvent {
        state,
        repeat: false,
        key,
        modifiers: Modifiers::default(),
    }
}

fn accept(ui: &mut Ui, view: ViewId, width: f32, height: f32) -> Result<()> {
    ui.flush()?;
    ui.layout(
        view,
        Size {
            width: px(width),
            height: px(height),
        },
    )?;
    let frame = ui.prepare_pointer_frame(view)?;
    ui.accept_pointer_frame(frame)
}

fn find_button_nodes(ui: &Ui, view: ViewId) -> Result<Vec<NodeId>> {
    let tree = ui.semantic_tree(view)?;
    let mut out = Vec::new();
    let mut stack = vec![ui.root(view)?];
    while let Some(node) = stack.pop() {
        if let Some(sem) = tree.get(node)
            && sem.role == Role::Button
        {
            out.push(node);
        }
        let children: Vec<NodeId> = ui.children(view, node)?.collect();
        stack.extend(children.into_iter().rev());
    }
    Ok(out)
}

fn fill_colors(ui: &mut Ui, view: ViewId, node: NodeId) -> Result<Vec<Fill>> {
    let mut draws = Vec::new();
    ui.paint(view, node, &mut draws)?;
    Ok(draws
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Fill { fill, .. } => Some(fill),
            _ => None,
        })
        .collect())
}

fn border_widths(ui: &mut Ui, view: ViewId, node: NodeId) -> Result<Vec<solor::Pixels>> {
    let mut draws = Vec::new();
    ui.paint(view, node, &mut draws)?;
    Ok(draws
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Border { paint, .. } => Some(paint.widths.top),
            _ => None,
        })
        .collect())
}

fn fill_radii(
    ui: &mut Ui,
    view: ViewId,
    node: NodeId,
) -> Result<Vec<solor::style::Corners<solor::Pixels>>> {
    let mut draws = Vec::new();
    ui.paint(view, node, &mut draws)?;
    Ok(draws
        .into_iter()
        .filter_map(|draw| match draw {
            Draw::Fill { corner_radii, .. } => Some(corner_radii),
            _ => None,
        })
        .collect())
}

struct SizedTestTheme {
    width: f32,
    primary_bg: Rgba,
}

impl WidgetTheme for SizedTestTheme {
    fn name(&self) -> &'static str {
        "sized-test"
    }

    fn mode(&self) -> ThemeMode {
        ThemeMode::Light
    }

    fn palette(&self) -> ThemePalette {
        ThemePalette {
            primary: self.primary_bg,
            ..ThemePalette::default()
        }
    }

    fn button_style(&self, spec: ButtonSpec<'_>, state: ButtonState) -> ButtonStyle {
        let mut s = ButtonStyle::unstyled(spec, state);
        s.width = Length::from(px(self.width));
        if spec.variant == Some("primary") {
            s.bg = Fill::Solid(self.primary_bg);
        }
        s
    }
}

#[test]
fn button_handles_pointer_keyboard_semantic_click_and_disabled_suppression() -> Result<()> {
    let mut ui = Ui::new();
    let clicks = ui.context().signal(0_usize);
    let disabled = ui.context().signal(false);
    let focus_handle = FocusHandle::new();

    let view = ui.mount(component(move |_| {
        div().w(px(300.0)).h(px(120.0)).p(px(16.0)).child(
            Button::new("Save")
                .variant("primary")
                .focus_handle(focus_handle)
                .disabled(disabled)
                .on_press(move |cx| cx.update_in_place(clicks, |n| *n += 1)),
        )
    }))?;

    accept(&mut ui, view, 300.0, 120.0)?;
    let buttons = find_button_nodes(&ui, view)?;
    assert_eq!(buttons.len(), 1);
    let btn = buttons[0];
    let geom = ui.geometry(view, btn).expect("laid-out button geometry");
    let cx_pt = geom.origin.x.get() + geom.metrics.size.width.get() * 0.5;
    let cy_pt = geom.origin.y.get() + geom.metrics.size.height.get() * 0.5;

    // 1. Pointer activation.
    ui.dispatch_pointer(view, Down(mouse_sample(1, cx_pt, cy_pt), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, cx_pt, cy_pt), Primary))?;
    ui.flush()?;
    assert_eq!(*ui.context().read(clicks)?, 1);

    // 2. Keyboard activation via Enter and Space release.
    ui.focus(view, btn)?;
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Up))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Down))?;
    ui.dispatch_key(view, &key_event(Key::Space, KeyState::Up))?;
    ui.flush()?;
    assert_eq!(*ui.context().read(clicks)?, 3);

    // 3. Semantic Click action.
    assert!(ui.dispatch_semantic_action(view, btn, SemanticAction::Click)?);
    ui.flush()?;
    assert_eq!(*ui.context().read(clicks)?, 4);

    // 4. Disabled suppresses pointer, keyboard, and semantic activation.
    ui.context().set(disabled, true)?;
    accept(&mut ui, view, 300.0, 120.0)?;
    ui.dispatch_pointer(view, Down(mouse_sample(1, cx_pt, cy_pt), Primary))?;
    ui.dispatch_pointer(view, Up(mouse_sample(1, cx_pt, cy_pt), Primary))?;
    ui.dispatch_key(view, &key_event(Key::Enter, KeyState::Down))?;
    assert!(!ui.dispatch_semantic_action(view, btn, SemanticAction::Click)?);
    ui.flush()?;
    assert_eq!(*ui.context().read(clicks)?, 4);

    Ok(())
}

#[test]
fn widget_theme_runtime_updates_controls_live_and_honors_explicit_theme_override() -> Result<()> {
    let mut ui = Ui::new();
    let shared_runtime = ui.context().signal(None::<WidgetThemeRuntime>);
    let pinned_runtime = ui.context().signal(None::<WidgetThemeRuntime>);

    let view = ui.mount(component(move |cx| {
        let shared = WidgetThemeRuntime::new(
            cx,
            SizedTestTheme {
                width: 126.0,
                primary_bg: rgb(0x0f766e),
            },
        );
        let pinned = WidgetThemeRuntime::new(
            cx,
            SizedTestTheme {
                width: 126.0,
                primary_bg: rgb(0x2563eb),
            },
        );
        let _ = cx.set(shared_runtime, Some(shared));
        let _ = cx.set(pinned_runtime, Some(pinned));

        provide_widget_theme(
            shared,
            div()
                .w(px(500.0))
                .h(px(200.0))
                .flex_col()
                .gap(px(12.0))
                .child(Button::new("Pinned Theme").theme(pinned))
                .child(Button::new("Follows Context")),
        )
    }))?;

    accept(&mut ui, view, 500.0, 200.0)?;
    let shared = ui.context().read(shared_runtime)?.unwrap();
    let pinned = ui.context().read(pinned_runtime)?.unwrap();
    let buttons = find_button_nodes(&ui, view)?;
    assert_eq!(buttons.len(), 2);
    assert_eq!(
        ui.geometry(view, buttons[0]).unwrap().metrics.size.width,
        px(126.0)
    );
    assert_eq!(
        ui.geometry(view, buttons[1]).unwrap().metrics.size.width,
        px(126.0)
    );

    // Swapping the shared context theme updates the follower without remounting or touching the pinned button.
    {
        let mut cx = ui.context();
        shared.set(
            &mut cx,
            SizedTestTheme {
                width: 184.0,
                primary_bg: rgb(0x7c3aed),
            },
        )?;
    }
    accept(&mut ui, view, 500.0, 200.0)?;
    assert_eq!(
        ui.geometry(view, buttons[0]).unwrap().metrics.size.width,
        px(126.0)
    );
    assert_eq!(
        ui.geometry(view, buttons[1]).unwrap().metrics.size.width,
        px(184.0)
    );

    // Updating the pinned theme updates buttons[0] directly.
    {
        let mut cx = ui.context();
        pinned.set(
            &mut cx,
            SizedTestTheme {
                width: 152.0,
                primary_bg: rgb(0x059669),
            },
        )?;
    }
    accept(&mut ui, view, 500.0, 200.0)?;
    assert_eq!(
        ui.geometry(view, buttons[0]).unwrap().metrics.size.width,
        px(152.0)
    );
    assert_eq!(
        ui.geometry(view, buttons[1]).unwrap().metrics.size.width,
        px(184.0)
    );

    Ok(())
}

#[test]
fn button_supports_four_layer_customization_and_focus_visible_outline() -> Result<()> {
    let mut ui = Ui::new();
    let accent_sig = ui.context().signal(rgb(0x0f766e));
    let height_sig = ui.context().signal(px(38.0));
    let decorator_sentinel = rgb(0xf59e0b);
    let live_bg = rgb(0x7c2d12);

    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(
            cx,
            SizedTestTheme {
                width: 140.0,
                primary_bg: rgb(0x0f766e),
            },
        );
        provide_widget_theme(
            runtime,
            div()
                .w(px(400.0))
                .h(px(260.0))
                .flex_col()
                .gap(px(12.0))
                // Layer 1 + Theme + Layer 2 direct Styled partial-edge override (rounded_tl = 0, others stay 6px)
                .child(
                    Button::new("Themed + Direct Styled")
                        .primary()
                        .rounded_tl(px(0.0))
                        .transition_duration(Duration::ZERO),
                )
                // Layer 3 reactive style_with_cx + Layer 4 decorate custom paint
                .child(
                    Button::new("Reactive + Decorated")
                        .transition_duration(Duration::ZERO)
                        .style_with_cx(move |s, _state, r| {
                            s.height = Length::from(*r.read(height_sig)?);
                            s.bg = Fill::Solid(*r.read(accent_sig)?);
                            s.label_weight = 700;
                            Ok(())
                        })
                        .decorate(move |node, _state, _cx| {
                            node.paint(move |paint_cx| {
                                paint_cx.fill_rect(
                                    solor::layout::Origin::default(),
                                    Size {
                                        width: px(4.0),
                                        height: px(4.0),
                                    },
                                    decorator_sentinel,
                                )
                            })
                        }),
                ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 260.0)?;
    let buttons = find_button_nodes(&ui, view)?;
    assert_eq!(buttons.len(), 2);

    // Direct Styled partial-edge override overrides only top-left corner while preserving theme's 6px others.
    let radii = fill_radii(&mut ui, view, buttons[0])?;
    assert!(radii.iter().any(|r| {
        r.top_left == px(0.0)
            && r.top_right == px(6.0)
            && r.bottom_right == px(6.0)
            && r.bottom_left == px(6.0)
    }));

    // Initially blurred: no 2px focus-visible outline.
    let idle_borders = border_widths(&mut ui, view, buttons[0])?;
    assert!(!idle_borders.contains(&px(2.0)));

    // Tab navigation focuses buttons[0] via keyboard, activating its 2px focus-visible outline.
    ui.dispatch_key(view, &key_event(NamedKey::Tab.into(), KeyState::Down))?;
    accept(&mut ui, view, 400.0, 260.0)?;
    assert_eq!(ui.focused(view)?, Some(buttons[0]));
    let focused_borders = border_widths(&mut ui, view, buttons[0])?;
    assert!(focused_borders.contains(&px(2.0)));

    // Blurring removes the focus-visible outline cleanly.
    ui.blur(view)?;
    accept(&mut ui, view, 400.0, 260.0)?;
    let blurred_borders = border_widths(&mut ui, view, buttons[0])?;
    assert!(!blurred_borders.contains(&px(2.0)));

    // Mutate signals read by `.style_with_cx(...)`: height & background update reactively, decorator paints.
    ui.context().set(height_sig, px(46.0))?;
    ui.context().set(accent_sig, live_bg)?;
    accept(&mut ui, view, 400.0, 260.0)?;

    assert_eq!(
        ui.geometry(view, buttons[1]).unwrap().metrics.size.height,
        px(46.0)
    );
    let custom_fills = fill_colors(&mut ui, view, buttons[1])?;
    assert!(custom_fills.contains(&Fill::Solid(live_bg)));
    assert!(custom_fills.contains(&Fill::Solid(decorator_sentinel)));

    Ok(())
}

#[test]
fn button_paints_dense_gradient_via_direct_styled_bg() -> Result<()> {
    use solor::raster::{DeviceSize, RasterScale};
    use solor_render_cpu::pixels::Surface;

    let mut ui = Ui::new();
    let size = DeviceSize {
        width: 256,
        height: 40,
    };
    let view = ui.mount(component(|_| {
        let stops: Vec<_> = (0..=128)
            .map(|i| {
                let color = if i < 96 {
                    Rgba::new((i * 2) as u8, 0, 0, 255)
                } else {
                    rgb(0x2876ba)
                };
                color_stop(color, i as f32 / 128.0)
            })
            .collect();
        Button::new("")
            .w(px(256.0))
            .h(px(40.0))
            .rounded(px(0.0))
            .bg(linear_gradient(90.0, stops).expect("valid gradient"))
    }))?;
    ui.layout(view, size.at_unit_scale())?;
    let frame = ui.record_frame(view)?;
    let surface = Surface::draw_view(&frame, size, RasterScale::ONE)?;
    let row = &surface.rgba.as_chunks::<4>().0[20 * 256..21 * 256];
    assert!(row[64][0].abs_diff(64) <= 1);
    assert_eq!(row[224], [0x28, 0x76, 0xba, 255]);
    Ok(())
}

#[test]
fn buttons_in_horizontal_row_do_not_shrink_or_wrap_labels() -> Result<()> {
    let mut ui = Ui::new();
    let view = ui.mount(component(|_| {
        div()
            .w(px(800.0))
            .h(px(300.0))
            .flex()
            .flex_col()
            .items_stretch()
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
                    .flex_shrink(0.0)
                    .p(px(24.0))
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(Button::new("Follow").size(ControlSize::Sm))
                            .child(Button::new("Clear Glass").size(ControlSize::Sm))
                            .child(Button::new("Smoked").size(ControlSize::Sm)),
                    ),
            )
    }))?;

    accept(&mut ui, view, 800.0, 300.0)?;
    let root = ui.root(view)?;
    let content = ui.children(view, root)?.next().unwrap();
    let row = ui.children(view, content)?.next().unwrap();
    assert_eq!(
        ui.geometry(view, content).unwrap().metrics.size.width,
        px(800.0)
    );
    assert_eq!(
        ui.geometry(view, row).unwrap().metrics.size.width,
        px(752.0)
    );

    let buttons = find_button_nodes(&ui, view)?;
    assert_eq!(buttons.len(), 3);

    let g0 = ui.geometry(view, buttons[0]).unwrap();
    let g1 = ui.geometry(view, buttons[1]).unwrap();
    let g2 = ui.geometry(view, buttons[2]).unwrap();

    // All three buttons stay on a single horizontal row at Sm height (28px).
    assert_eq!(g0.origin.y, g1.origin.y);
    assert_eq!(g1.origin.y, g2.origin.y);
    assert!(g1.origin.x > g0.origin.x);
    assert!(g2.origin.x > g1.origin.x);
    assert_eq!(g0.metrics.size.height, px(28.0));
    assert_eq!(g1.metrics.size.height, px(28.0));
    assert_eq!(g2.metrics.size.height, px(28.0));

    Ok(())
}

const TEST_BUTTON_SVG: &[u8] =
    br#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="6"/></svg>"#;

#[test]
fn button_supports_builtin_custom_and_suffix_icons() -> Result<()> {
    let mut ui = Ui::new();
    let suffix_color = rgb(0x10b981);
    let custom_suffix = IconSource::custom(move |icon_cx, _| {
        let size = icon_cx.size.clone();
        div()
            .w(size.clone())
            .h(size)
            .paint(move |paint_cx| {
                paint_cx.fill_rounded_rect(
                    solor::layout::Origin::default(),
                    paint_cx.size,
                    px(2.0),
                    suffix_color,
                )
            })
            .into_element()
    });

    let view = ui.mount(component(move |_| {
        div()
            .flex()
            .flex_row()
            .gap(px(8.0))
            .child(Button::new("Built-in").icon(BuiltinIcon::Search))
            .child(
                Button::new("Prefix + Suffix")
                    .prefix_icon(TEST_BUTTON_SVG)
                    .suffix_icon(custom_suffix.clone()),
            )
    }))?;

    accept(&mut ui, view, 400.0, 120.0)?;
    let frame = ui.record_frame(view)?;
    let has_svg = frame.draws().iter().any(|d| matches!(d, Draw::Svg { .. }));
    let has_suffix_sentinel = frame
        .draws()
        .iter()
        .any(|d| matches!(d, Draw::Fill { fill, .. } if *fill == Fill::Solid(suffix_color)));
    assert!(has_svg);
    assert!(has_suffix_sentinel);
    Ok(())
}

#[test]
fn button_applies_theme_label_color_and_honors_direct_styled_text_override() -> Result<()> {
    let mut ui = Ui::new();
    let custom_ink = rgb(0xfacc15);
    let view = ui.mount(component(move |cx| {
        let runtime = WidgetThemeRuntime::new(
            cx,
            SizedTestTheme {
                width: 120.0,
                primary_bg: rgb(0x1d4ed8),
            },
        );
        provide_widget_theme(
            runtime,
            div()
                .flex_row()
                .gap(px(8.0))
                .child(Button::new("Themed").primary())
                .child(Button::new("Custom Ink").primary().text_color(custom_ink)),
        )
    }))?;

    accept(&mut ui, view, 400.0, 120.0)?;
    let buttons = find_button_nodes(&ui, view)?;
    assert_eq!(buttons.len(), 2);

    let mut themed_draws = Vec::new();
    let themed_label = ui.children(view, buttons[0])?.next().unwrap();
    ui.paint(view, themed_label, &mut themed_draws)?;
    assert!(themed_draws.iter().any(|d| matches!(
        d,
        Draw::Text { color: solor::Ink::Solid(c), .. } if *c == rgb(0xffffff)
    )));

    let mut custom_draws = Vec::new();
    let custom_label = ui.children(view, buttons[1])?.next().unwrap();
    ui.paint(view, custom_label, &mut custom_draws)?;
    assert!(custom_draws.iter().any(|d| matches!(
        d,
        Draw::Text { color: solor::Ink::Solid(c), .. } if *c == custom_ink
    )));
    Ok(())
}

#[test]
fn button_with_icon_and_initially_empty_reactive_label_displays_updates() -> Result<()> {
    let mut ui = Ui::new();
    let label = ui.context().signal(solor::SharedString::from(""));

    let view = ui.mount(component(move |_| {
        div()
            .flex_row()
            .child(Button::new(label).icon(BuiltinIcon::Search))
    }))?;

    accept(&mut ui, view, 320.0, 100.0)?;
    let initial_frame = ui.record_frame(view)?;
    assert!(
        !initial_frame
            .draws()
            .iter()
            .any(|d| matches!(d, Draw::Text { .. })),
        "initially empty reactive icon button should not paint a text node"
    );

    ui.context()
        .set(label, solor::SharedString::from("Search now"))?;
    accept(&mut ui, view, 320.0, 100.0)?;
    let updated_frame = ui.record_frame(view)?;
    assert!(
        updated_frame.draws().iter().any(
            |d| matches!(d, Draw::Text { paragraph, .. } if paragraph.text.as_str() == "Search now")
        ),
        "updating reactive label signal must mount and render button text"
    );

    ui.context().set(label, solor::SharedString::from(""))?;
    accept(&mut ui, view, 320.0, 100.0)?;
    let cleared_frame = ui.record_frame(view)?;
    assert!(
        !cleared_frame
            .draws()
            .iter()
            .any(|d| matches!(d, Draw::Text { .. })),
        "clearing reactive label signal should unmount button text"
    );

    Ok(())
}
