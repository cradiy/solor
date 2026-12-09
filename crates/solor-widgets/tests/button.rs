//! Integration tests for [`Button`], [`ThemeRuntime`], material isolation, scopes, and semantics.
use std::time::Duration;

use anyhow::Result;
use solor::{
    Draw, Fill, FocusHandle, IntoElement, NodeId, Styled, Ui, ViewId, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers, NamedKey},
    layout::Size,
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
    BorderMotion, BuiltinIcon, Button, ButtonPart, ControlSize, IconSource, MaterialMode,
    ModeValues, StyleGradient, StylePatch, StyleSet, Theme, ThemeConfig, ThemeRuntime, ThemeScope,
    ThemeStore, WidgetStyled, default_styles, default_theme, provide_scope, provide_theme,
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

fn sized_theme(base_width: f32, compact_width: f32) -> Theme {
    let mut theme = default_theme();
    let compact = StyleSet::new()
        .extends("neutral")
        .length("measure", ModeValues::constant(px(compact_width)));
    theme.style_sets.get_mut("neutral").unwrap().tokens.insert(
        "measure".into(),
        solor_widgets::TokenDefinition::Length(ModeValues::constant(px(base_width))),
    );
    theme.style_sets.insert("compact".into(), compact);
    theme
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
fn injected_theme_updates_controls_preserves_explicit_scopes_and_rejects_invalid_atomically()
-> Result<()> {
    let mut ui = Ui::new();
    let runtime_holder = ui.context().signal(None::<ThemeRuntime>);

    let view = ui.mount(component(move |cx| {
        let mut styles = default_styles();
        styles.recipe_mut("button").unwrap().base =
            std::mem::take(&mut styles.recipe_mut("button").unwrap().base)
                .w(solor_widgets::Token::<solor::Pixels>::new("measure"));
        let store = ThemeStore::new(sized_theme(126.0, 184.0), "light").unwrap();
        let runtime = ThemeRuntime::with_styles(cx, store, "neutral", styles).unwrap();
        let _ = cx.set(runtime_holder, Some(runtime));

        provide_theme(
            runtime,
            div()
                .w(px(500.0))
                .h(px(200.0))
                .flex_col()
                .gap(px(12.0))
                .child(Button::new("Pinned Neutral").scope(ThemeScope::with_style_set("neutral")))
                .child(Button::new("Follows Set")),
        )
    }))?;

    accept(&mut ui, view, 500.0, 200.0)?;
    let runtime = ui.context().read(runtime_holder)?.unwrap();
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

    // Switch style set to "compact": explicit-scoped button preserves "neutral" (126), follower switches to 184.
    {
        let mut cx = ui.context();
        runtime.set_style_set(&mut cx, "compact")?;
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

    // Atomically apply a new ThemeConfig: pinned button updates to new neutral width (152), follower to 238.
    {
        let mut cx = ui.context();
        runtime.apply_config(
            &mut cx,
            ThemeConfig::new(sized_theme(152.0, 238.0), "dark", "compact")?,
        )?;
    }
    accept(&mut ui, view, 500.0, 200.0)?;
    assert_eq!(
        ui.geometry(view, buttons[0]).unwrap().metrics.size.width,
        px(152.0)
    );
    assert_eq!(
        ui.geometry(view, buttons[1]).unwrap().metrics.size.width,
        px(238.0)
    );

    // Invalid updates must fail without altering revision, mode, style_set, or rendered bounds.
    let rev_before = runtime.revision(&ui.context())?;
    {
        let mut cx = ui.context();
        assert!(runtime.set_style_set(&mut cx, "absent").is_err());
        assert!(runtime.set_mode(&mut cx, "absent").is_err());
        let bad_config = ThemeConfig {
            theme: default_theme(),
            mode: "light".into(),
            style_set: "neutral".into(),
        };
        // Current custom button recipe references `"measure"` token which `default_theme()` lacks!
        assert!(runtime.apply_config(&mut cx, bad_config).is_err());
    }
    assert_eq!(runtime.revision(&ui.context())?, rev_before);
    assert_eq!(runtime.style_set(&ui.context())?, "compact");
    assert_eq!(runtime.mode(&ui.context())?, "dark");
    assert_eq!(
        ui.geometry(view, buttons[0]).unwrap().metrics.size.width,
        px(152.0)
    );
    assert_eq!(
        ui.geometry(view, buttons[1]).unwrap().metrics.size.width,
        px(238.0)
    );

    Ok(())
}

#[test]
fn material_channel_defaults_to_plain_and_noop_updates_do_not_invalidate_controls() -> Result<()> {
    let mut ui = Ui::new();
    let runtime_holder = ui.context().signal(None::<ThemeRuntime>);
    let dynamic_pref = ui.context().signal(Some(MaterialMode::Plain));

    let view = ui.mount(component(move |cx| {
        let runtime = ThemeRuntime::default_in(cx);
        let _ = cx.set(runtime_holder, Some(runtime));
        provide_theme(
            runtime,
            div()
                .w(px(500.0))
                .h(px(300.0))
                .flex_col()
                .gap(px(12.0))
                .child(Button::new("Following").transition_duration(Duration::ZERO))
                .child(
                    Button::new("Fixed Plain")
                        .material_mode(MaterialMode::Plain)
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    Button::new("Text Button")
                        .variant("text")
                        .transition_duration(Duration::ZERO),
                )
                .child(
                    Button::new("Dynamic Binding")
                        .material_mode_signal(dynamic_pref)
                        .transition_duration(Duration::ZERO),
                ),
        )
    }))?;

    accept(&mut ui, view, 500.0, 300.0)?;
    let runtime = ui.context().read(runtime_holder)?.unwrap();
    assert_eq!(runtime.material_mode(&ui.context())?, MaterialMode::Plain);
    let buttons = find_button_nodes(&ui, view)?;
    assert_eq!(buttons.len(), 4);

    let mut scratch = Vec::new();
    ui.collect_repaints(view, &mut scratch)?;
    let rev_before = runtime.revision(&ui.context())?;

    {
        let mut cx = ui.context();
        runtime.set_material_mode(&mut cx, MaterialMode::Plain)?;
    }
    ui.flush()?;

    assert_eq!(runtime.revision(&ui.context())?, rev_before);
    let mut repaints = Vec::new();
    ui.collect_repaints(view, &mut repaints)?;
    assert!(repaints.is_empty());

    // Switching dynamic material preference from pinned Plain back to Follow (`None`) stays clean.
    ui.context().set(dynamic_pref, None)?;
    accept(&mut ui, view, 500.0, 300.0)?;
    assert_eq!(runtime.material_mode(&ui.context())?, MaterialMode::Plain);

    runtime.set_material_mode(&mut ui.context(), MaterialMode::Material3)?;
    accept(&mut ui, view, 500.0, 300.0)?;
    let height = |ui: &Ui, index: usize| {
        ui.geometry(view, buttons[index])
            .unwrap()
            .metrics
            .size
            .height
    };
    assert_eq!(height(&ui, 0), px(40.));
    assert_eq!(height(&ui, 1), px(34.));
    assert_eq!(height(&ui, 3), px(40.));
    ui.context().set(dynamic_pref, Some(MaterialMode::Plain))?;
    accept(&mut ui, view, 500.0, 300.0)?;
    assert_eq!(height(&ui, 3), px(34.));

    Ok(())
}

#[test]
fn button_supports_nested_provide_scope_dynamic_style_and_focus_visible_outline() -> Result<()> {
    let mut ui = Ui::new();
    let dynamic_patch = ui.context().signal(StylePatch::default());
    let custom_bg = rgb(0x7c2d12);
    let scoped_color = rgb(0x0f766e);

    let view = ui.mount(component(move |cx| {
        let runtime = ThemeRuntime::default_in(cx);
        provide_theme(
            runtime,
            provide_scope(
                ThemeScope::new().color("primary", scoped_color),
                div()
                    .w(px(400.0))
                    .h(px(200.0))
                    .flex_col()
                    .gap(px(12.0))
                    .child(Button::new("Scoped Primary").variant("primary"))
                    .child(
                        Button::new("Live Custom")
                            .transition_duration(Duration::ZERO)
                            .part(ButtonPart::Label, |s| s.font_weight(700))
                            .dynamic_style(dynamic_patch),
                    ),
            ),
        )
    }))?;

    accept(&mut ui, view, 400.0, 200.0)?;
    let buttons = find_button_nodes(&ui, view)?;
    assert_eq!(buttons.len(), 2);

    let scoped_fills = fill_colors(&mut ui, view, buttons[0])?;
    assert!(scoped_fills.contains(&Fill::Solid(scoped_color)));

    // Initially blurred: only the 1px button border draws (no 2px focus-visible outline).
    let idle_borders = border_widths(&mut ui, view, buttons[0])?;
    assert!(!idle_borders.contains(&px(2.0)));

    // Tab navigation focuses buttons[0] via keyboard, activating its 2px focus-visible outline.
    ui.dispatch_key(view, &key_event(NamedKey::Tab.into(), KeyState::Down))?;
    accept(&mut ui, view, 400.0, 200.0)?;
    assert_eq!(ui.focused(view)?, Some(buttons[0]));
    let focused_borders = border_widths(&mut ui, view, buttons[0])?;
    assert!(focused_borders.contains(&px(2.0)));

    // Blurring removes the focus-visible outline cleanly.
    ui.blur(view)?;
    accept(&mut ui, view, 400.0, 200.0)?;
    let blurred_borders = border_widths(&mut ui, view, buttons[0])?;
    assert!(!blurred_borders.contains(&px(2.0)));

    // Mutate live StylePatch with solid background and flowing angular border gradient.
    let updated = StylePatch::default()
        .h(px(46.0))
        .bg(custom_bg)
        .border(px(2.0))
        .border_gradient(StyleGradient::angular(
            0.0,
            [(0.0, rgb(0xffffff).into()), (1.0, custom_bg.into())],
        ))
        .border_motion(BorderMotion::Flow {
            seconds_per_cycle: 2.0,
        });
    ui.context().set(dynamic_patch, updated)?;
    accept(&mut ui, view, 400.0, 200.0)?;

    assert_eq!(
        ui.geometry(view, buttons[1]).unwrap().metrics.size.height,
        px(46.0)
    );
    let custom_fills = fill_colors(&mut ui, view, buttons[1])?;
    assert!(custom_fills.contains(&Fill::Solid(custom_bg)));

    Ok(())
}

#[test]
fn button_paints_dense_gradient_with_a_scoped_end_color() -> Result<()> {
    use solor::raster::{DeviceSize, RasterScale};
    use solor_render_cpu::pixels::Surface;
    use solor_widgets::Token;

    let mut ui = Ui::new();
    let size = DeviceSize {
        width: 256,
        height: 40,
    };
    let view = ui.mount(component(|cx| {
        let stops = (0..=128).map(|i| {
            let color = if i < 96 {
                solor::Rgba::new((i * 2) as u8, 0, 0, 255).into()
            } else {
                Token::new("accent").into()
            };
            (i as f32 / 128.0, color)
        });
        provide_theme(
            ThemeRuntime::default_in(cx),
            provide_scope(
                ThemeScope::new().color("accent", rgb(0x2876ba)),
                Button::new("").bg_gradient(StyleGradient::linear(90.0, stops)),
            ),
        )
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

    let view = ui.mount(component(move |cx| {
        let runtime = ThemeRuntime::default_in(cx);
        provide_theme(
            runtime,
            div()
                .flex()
                .flex_row()
                .gap(px(8.0))
                .child(Button::new("Built-in").icon(BuiltinIcon::Search))
                .child(
                    Button::new("Prefix + Suffix")
                        .prefix_icon(TEST_BUTTON_SVG)
                        .suffix_icon(custom_suffix.clone()),
                ),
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
fn material_ink_expands_at_the_press_and_retires_after_release() -> Result<()> {
    let mut ui = Ui::new();
    let runtime = ThemeRuntime::default_in(&mut ui.context());
    runtime.set_material_mode(&mut ui.context(), MaterialMode::Material3)?;
    let view = ui.mount(component(move |_| {
        provide_theme(
            runtime,
            div()
                .p(px(16.))
                .child(Button::new("Save").variant("filled")),
        )
    }))?;
    let present = |ui: &mut Ui| -> Result<_> {
        accept(ui, view, 240., 100.)?;
        Ok(ui.record_frame(view)?)
    };
    present(&mut ui)?;
    let button = find_button_nodes(&ui, view)?[0];
    let bounds = ui.geometry(view, button).unwrap();
    let pointer = mouse_sample(1, bounds.origin.x.get() + 12., bounds.origin.y.get() + 15.);
    ui.dispatch_pointer(view, Down(pointer, Primary))?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::ZERO)?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(60))?;
    let frame = present(&mut ui)?;
    let (origin, size) = frame
        .draws()
        .iter()
        .find_map(|draw| match draw {
            Draw::Fill {
                origin,
                size,
                fill: Fill::Solid(c),
                ..
            } if c.alpha == 26 && c.red == 255 => Some((*origin, *size)),
            _ => None,
        })
        .expect("expanding ink");
    assert!(
        (origin.x + size.width * 0.5 - pointer.position.x)
            .get()
            .abs()
            < 1.
    );
    assert!(
        (origin.y + size.height * 0.5 - pointer.position.y)
            .get()
            .abs()
            < 1.
    );
    ui.dispatch_frame(view, Duration::from_millis(300))?;
    assert!(!present(&mut ui)?.requests_animation_frame());
    ui.dispatch_pointer(view, Up(pointer, Primary))?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(320))?;
    present(&mut ui)?;
    ui.dispatch_frame(view, Duration::from_millis(520))?;
    assert!(!present(&mut ui)?.requests_animation_frame());
    Ok(())
}
