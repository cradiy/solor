//! Unit, theming, localization, and offscreen CPU rasterization tests for generic
//! `solor_widgets` controls (`ActionButton`, `SlideToConfirm`, `Counter`, `DateReel`) under both
//! `NeutralTheme` and `LiquidGlassTheme`.
use std::{cell::Cell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    IntoElement, SharedString, Styled, Ui, component, div,
    keyboard::{Key, KeyEvent, KeyState, Modifiers},
    layout::{Origin, Size},
    platform::{WindowBackground, WindowEvent, WindowHandler},
    pointer::{
        Modifiers as PointerModifiers, PointerButton, PointerId, PointerInput, PointerKind,
        PointerSample,
    },
    px,
    raster::{DeviceSize, RasterScale},
    rgb,
    style::Property,
};
use solor_liquid_glass::LiquidGlassTheme;
use solor_neutral::NeutralTheme;
use solor_render_cpu::CpuWindow;
use solor_widgets::{
    ActionButton, ActionButtonPhase, BuiltinIcon, Button, ControlSize, Counter, DateReel,
    DateReelLabels, DateReelMode, DateReelValue, SlideToConfirm, SlideToConfirmPhase, ThemeMode,
    WidgetTheme, WidgetThemeRuntime, icon::IconSource, provide_widget_theme,
};

fn sample(x: f32, y: f32) -> PointerSample {
    PointerSample {
        id: PointerId(1),
        kind: PointerKind::Mouse,
        position: Origin { x: px(x), y: px(y) },
        modifiers: PointerModifiers::default(),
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

#[test]
fn date_reel_value_clamps_calendar_bounds_and_formats_iso() {
    // Leap year preserves Feb 29; non-leap & century rules clamp to Feb 28.
    assert_eq!(DateReelValue::days_in_month(2024, 2), 29);
    assert_eq!(DateReelValue::days_in_month(2025, 2), 28);
    assert_eq!(DateReelValue::days_in_month(2000, 2), 29);
    assert_eq!(DateReelValue::days_in_month(1900, 2), 28);

    assert_eq!(DateReelValue::new(2024, 2, 29, 9, 5).day, 29);
    assert_eq!(DateReelValue::new(2025, 2, 31, 9, 5).day, 28);
    assert_eq!(
        DateReelValue::new(2026, 4, 31, 25, 90),
        DateReelValue::new(2026, 4, 30, 23, 59)
    );

    let v = DateReelValue::new(2026, 6, 15, 8, 7);
    assert_eq!(v.format_iso(DateReelMode::DateTime), "2026-06-15T08:07");
    assert_eq!(v.format_iso(DateReelMode::Date), "2026-06-15");
    assert_eq!(v.format_iso(DateReelMode::Time), "08:07");
}

#[test]
fn generic_widgets_adapt_and_render_under_neutral_and_liquid_glass_themes() -> Result<()> {
    let themes: Vec<(&str, Rc<dyn WidgetTheme>)> = vec![
        ("neutral", Rc::new(NeutralTheme::light())),
        ("glass-light", Rc::new(LiquidGlassTheme::light())),
        ("glass-dark", Rc::new(LiquidGlassTheme::dark())),
    ];

    for (name, theme) in themes {
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |cx| {
                let runtime = WidgetThemeRuntime::from_rc(cx, Rc::clone(&theme));
                let action_phase = cx.signal(ActionButtonPhase::Idle);
                let slide_phase = cx.signal(SlideToConfirmPhase::Idle);
                let count = cx.signal(1240_i64);
                let reel = cx.signal(DateReelValue::new(2026, 6, 15, 14, 30));

                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .bg(rgb(0x1e293b))
                        .p(px(16.0))
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(ActionButton::new("Deploy", action_phase).variant("primary"))
                                .child(
                                    Counter::new(Property::from_signal(count, |&v| v))
                                        .prefix("$")
                                        .grouping(true),
                                ),
                        )
                        .child(SlideToConfirm::new("Slide to unlock", slide_phase))
                        .child(DateReel::new(reel))
                        .into_element(),
                )
            }),
            WindowBackground::Opaque,
        )?;
        let frame = window.frame(
            Size {
                width: px(420.0),
                height: px(340.0),
            },
            RasterScale::ONE,
        )?;
        assert!(
            !frame.rgba.is_empty(),
            "{name} should rasterize all four themed widgets offscreen"
        );
    }
    Ok(())
}

#[test]
fn action_button_handles_clicks_state_gating_and_renders_cpu_frames() -> Result<()> {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let state_seen = Rc::new(Cell::new(ActionButtonPhase::Idle));
        let clicks = Rc::new(Cell::new(0_usize));

        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component({
                let state_seen = Rc::clone(&state_seen);
                let clicks = Rc::clone(&clicks);
                move |cx| {
                    let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::new(mode));
                    let st = cx.signal(ActionButtonPhase::Idle);
                    let disabled = cx.signal(false);

                    let clicks_cb = Rc::clone(&clicks);
                    let seen_action = Rc::clone(&state_seen);
                    let seen_complete = Rc::clone(&state_seen);
                    let seen_disable = Rc::clone(&state_seen);
                    provide_widget_theme(
                        runtime,
                        div()
                            .w_full()
                            .h_full()
                            .bg(rgb(0x2563eb))
                            .p(px(16.0))
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(48.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        ActionButton::new("Deploy", st)
                                            .pending_label("Deploying")
                                            .success_label("Done")
                                            .variant("primary")
                                            .size(ControlSize::Md)
                                            .disabled(disabled)
                                            .on_action(move |cx| {
                                                clicks_cb.set(clicks_cb.get() + 1);
                                                seen_action.set(ActionButtonPhase::Pending);
                                                cx.set(st, ActionButtonPhase::Pending)
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_row()
                                    .gap(px(8.0))
                                    .child(
                                        Button::new("Complete").w(px(110.0)).h(px(36.0)).on_press(
                                            move |cx| {
                                                seen_complete.set(ActionButtonPhase::Success);
                                                cx.set(st, ActionButtonPhase::Success)
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new("Disable").w(px(110.0)).h(px(36.0)).on_press(
                                            move |cx| {
                                                seen_disable.set(ActionButtonPhase::Idle);
                                                cx.set(st, ActionButtonPhase::Idle)?;
                                                cx.set(disabled, true)
                                            },
                                        ),
                                    ),
                            )
                            .into_element(),
                    )
                }
            }),
            WindowBackground::Opaque,
        )?;

        let size = Size {
            width: px(280.0),
            height: px(140.0),
        };
        let idle_rgba = {
            let idle_frame = window.frame(size, RasterScale::ONE)?;
            assert_eq!(
                idle_frame.size,
                DeviceSize {
                    width: 280,
                    height: 140,
                }
            );
            idle_frame.rgba.to_vec()
        };
        window.frame_submitted()?;

        // Click near center of the top action button to trigger Idle -> Pending.
        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample(140.0, 40.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample(140.0, 40.0),
            PointerButton::Primary,
        )))?;
        assert_eq!(clicks.get(), 1);
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
        assert_eq!(state_seen.get(), ActionButtonPhase::Pending);

        // Repeat clicks while Pending must be ignored.
        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample(140.0, 40.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample(140.0, 40.0),
            PointerButton::Primary,
        )))?;
        assert_eq!(clicks.get(), 1);

        // Advance droplet merge animation, then switch to Success via the helper control.
        for step in 1..=8 {
            window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
            let _ = window.frame(size, RasterScale::ONE)?;
            window.frame_submitted()?;
        }
        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample(60.0, 92.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample(60.0, 92.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::FrameReady(Duration::from_millis(160)))?;
        let success_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
        window.frame_submitted()?;
        assert_eq!(state_seen.get(), ActionButtonPhase::Success);
        assert_ne!(idle_rgba, success_rgba);

        // Reset to Idle + disabled: clicking the action button must be ignored when disabled.
        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample(180.0, 92.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample(180.0, 92.0),
            PointerButton::Primary,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
        assert_eq!(state_seen.get(), ActionButtonPhase::Idle);

        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample(140.0, 40.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample(140.0, 40.0),
            PointerButton::Primary,
        )))?;
        assert_eq!(clicks.get(), 1);
    }
    Ok(())
}

#[test]
fn slide_to_confirm_enforces_threshold_supports_keyboard_and_renders_cpu() -> Result<()> {
    let state_seen = Rc::new(Cell::new(SlideToConfirmPhase::Idle));
    let confirms = Rc::new(Cell::new(0_usize));

    let mut window =
        CpuWindow::mount_with_background(
            Ui::new(),
            component({
                let state_seen = Rc::clone(&state_seen);
                let confirms = Rc::clone(&confirms);
                move |cx| {
                    let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
                    let st = cx.signal(SlideToConfirmPhase::Idle);

                    let seen_confirm = Rc::clone(&state_seen);
                    let seen_reset = Rc::clone(&state_seen);
                    let confirms_cb = Rc::clone(&confirms);
                    provide_widget_theme(
                        runtime,
                        div()
                            .w_full()
                            .h_full()
                            .bg(rgb(0x0f172a))
                            .p(px(20.0))
                            .flex_col()
                            .gap(px(12.0))
                            .child(
                                SlideToConfirm::new("Slide to pay", st)
                                    .pending_label("Sending")
                                    .success_label("Sent")
                                    .w(px(280.0))
                                    .on_confirm(move |cx| {
                                        confirms_cb.set(confirms_cb.get() + 1);
                                        seen_confirm.set(SlideToConfirmPhase::Success);
                                        cx.set(st, SlideToConfirmPhase::Success)
                                    }),
                            )
                            .child(Button::new("Reset").w(px(100.0)).h(px(36.0)).on_press(
                                move |cx| {
                                    seen_reset.set(SlideToConfirmPhase::Idle);
                                    cx.set(st, SlideToConfirmPhase::Idle)
                                },
                            ))
                            .into_element(),
                    )
                }
            }),
            WindowBackground::Opaque,
        )?;

    let size = Size {
        width: px(320.0),
        height: px(140.0),
    };
    let rest_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;

    // Short slow drag (~30% of track) must snap back without confirming.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(44.0, 44.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::FrameReady(Duration::from_millis(120)))?;
    window.event(WindowEvent::Pointer(PointerInput::Move(sample(
        110.0, 44.0,
    ))))?;
    window.event(WindowEvent::FrameReady(Duration::from_millis(320)))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(110.0, 44.0),
        PointerButton::Primary,
    )))?;
    assert_eq!(confirms.get(), 0);
    for step in 1..=20 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(
            320 + step * 16,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    assert_eq!(state_seen.get(), SlideToConfirmPhase::Idle);

    // Drag cleanly past the 0.90 threshold across track length (280px wide, starts at x=20).
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(44.0, 44.0),
        PointerButton::Primary,
    )))?;
    for (step, x) in [100.0_f32, 160.0, 220.0, 276.0].into_iter().enumerate() {
        window.event(WindowEvent::FrameReady(Duration::from_millis(
            660 + (step as u64 + 1) * 32,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Move(sample(x, 44.0))))?;
    }
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(276.0, 44.0),
        PointerButton::Primary,
    )))?;
    assert_eq!(confirms.get(), 1);
    window.event(WindowEvent::FrameReady(Duration::from_millis(850)))?;
    let confirmed_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;
    assert_eq!(state_seen.get(), SlideToConfirmPhase::Success);
    assert_ne!(rest_rgba, confirmed_rgba);

    // Reset via helper button, focus slider track via short tap, and confirm via keyboard Enter.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(60.0, 96.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(60.0, 96.0),
        PointerButton::Primary,
    )))?;
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    assert_eq!(state_seen.get(), SlideToConfirmPhase::Idle);

    window.event(WindowEvent::KeyboardFocus(true))?;
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(44.0, 44.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(44.0, 44.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Key(key_event(Key::Enter, KeyState::Down)))?;
    window.event(WindowEvent::Key(key_event(Key::Enter, KeyState::Up)))?;
    assert_eq!(confirms.get(), 2);
    Ok(())
}

#[test]
fn counter_renders_integer_decimal_and_custom_separators_across_updates() -> Result<()> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            let int_sig = cx.signal(1240_i64);
            let float_sig = cx.signal(62.5_f64);

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xf8fafc))
                    .p(px(16.0))
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        Counter::new(Property::from_signal(int_sig, |&v| v))
                            .prefix("$")
                            .grouping(true)
                            .grouping_separator(' ')
                            .font_size(px(28.0)),
                    )
                    .child(
                        Counter::from_f64(float_sig, 1)
                            .decimal_separator(',')
                            .suffix("%")
                            .font_size(px(16.0)),
                    )
                    .child(
                        Button::new("Bump")
                            .w(px(100.0))
                            .h(px(32.0))
                            .on_press(move |cx| {
                                cx.set(int_sig, 1599)?;
                                cx.set(float_sig, 88.2)
                            }),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = Size {
        width: px(280.0),
        height: px(150.0),
    };
    let initial_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;

    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(60.0, 100.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(60.0, 100.0),
        PointerButton::Primary,
    )))?;

    let mut latest_rgba = initial_rgba.clone();
    for step in 1..=16 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        latest_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
        window.frame_submitted()?;
    }
    assert_ne!(initial_rgba, latest_rgba);
    Ok(())
}

#[test]
fn date_reel_supports_custom_labels_modes_and_keyboard_navigation() -> Result<()> {
    let custom_months = [
        "M01", "M02", "M03", "M04", "M05", "M06", "M07", "M08", "M09", "M10", "M11", "M12",
    ];
    let default_labels = DateReelLabels::default();
    assert_eq!(
        default_labels.meridiem,
        [SharedString::from("AM"), SharedString::from("PM")]
    );

    for (mode, dark) in [
        (DateReelMode::DateTime, false),
        (DateReelMode::Date, true),
        (DateReelMode::Time, false),
    ] {
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |cx| {
                let theme = if dark {
                    LiquidGlassTheme::dark()
                } else {
                    LiquidGlassTheme::light()
                };
                let runtime = WidgetThemeRuntime::new(cx, theme);
                let val = cx.signal(DateReelValue::new(2026, 6, 15, 14, 30));
                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .bg(if dark { rgb(0x0b1220) } else { rgb(0xe2e8f0) })
                        .p(px(12.0))
                        .child(
                            DateReel::new(val)
                                .mode(mode)
                                .month_names(custom_months)
                                .meridiem_labels("am", "pm"),
                        )
                        .into_element(),
                )
            }),
            WindowBackground::Opaque,
        )?;
        let frame = window.frame(
            Size {
                width: px(420.0),
                height: px(220.0),
            },
            RasterScale::ONE,
        )?;
        assert!(!frame.rgba.is_empty());
    }

    // Verify ArrowDown updates the bound DateReelValue signal after focusing a column.
    let changed = Rc::new(Cell::new(None::<SharedString>));

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component({
            let changed = Rc::clone(&changed);
            move |cx| {
                let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
                let val = cx.signal(DateReelValue::new(2026, 6, 15, 14, 30));
                let changed_cb = Rc::clone(&changed);
                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .bg(rgb(0xf1f5f9))
                        .p(px(12.0))
                        .child(DateReel::new(val).mode(DateReelMode::Date).on_change(
                            move |next, _cx| {
                                changed_cb.set(Some(SharedString::from(
                                    next.format_iso(DateReelMode::Date),
                                )));
                                Ok(())
                            },
                        ))
                        .into_element(),
                )
            }
        }),
        WindowBackground::Opaque,
    )?;

    let size = Size {
        width: px(320.0),
        height: px(220.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    // Click inside first wheel column (Month) to give it focus, then step with ArrowDown.
    window.event(WindowEvent::KeyboardFocus(true))?;
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(42.0, 100.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(42.0, 100.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Key(key_event(Key::ArrowDown, KeyState::Down)))?;
    window.event(WindowEvent::Key(key_event(Key::ArrowDown, KeyState::Up)))?;
    let _ = window.frame(size, RasterScale::ONE)?;

    assert_eq!(changed.take().as_deref(), Some("2026-07-15"));
    Ok(())
}

#[test]
fn button_label_reveal_morphs_width_and_supports_icon_crossfade() -> Result<()> {
    for (use_glass, keep_icon) in [(false, true), (true, true), (true, false)] {
        let measured_size = Rc::new(Cell::new(None::<(f32, f32)>));
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component({
                let measured_size = Rc::clone(&measured_size);
                move |cx| {
                    let theme: Rc<dyn WidgetTheme> = if use_glass {
                        Rc::new(LiquidGlassTheme::light())
                    } else {
                        Rc::new(NeutralTheme::light())
                    };
                    let runtime = WidgetThemeRuntime::from_rc(cx, theme);
                    let revealed = cx.signal(false);
                    let measure_cb = Rc::clone(&measured_size);
                    provide_widget_theme(
                        runtime,
                        div()
                            .w_full()
                            .h_full()
                            .bg(rgb(0xf1f5f9))
                            .p(px(16.0))
                            .flex()
                            .flex_row()
                            .items_start()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .paint(move |paint_cx| {
                                        measure_cb.set(Some((
                                            paint_cx.size.width.get(),
                                            paint_cx.size.height.get(),
                                        )));
                                        Ok(())
                                    })
                                    .child(
                                        Button::new("Snooze")
                                            .icon(BuiltinIcon::Calendar)
                                            .label_revealed(revealed)
                                            .reveal_keep_icon(keep_icon)
                                            .on_press(move |cx| {
                                                let cur = *cx.read(revealed)?;
                                                cx.set(revealed, !cur)
                                            }),
                                    ),
                            )
                            .into_element(),
                    )
                }
            }),
            WindowBackground::Opaque,
        )?;

        let size = Size {
            width: px(280.0),
            height: px(100.0),
        };
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;

        let (w0, h0) = measured_size
            .get()
            .expect("initial button bounds should be painted");
        assert!(
            (w0 - h0).abs() <= 1.5,
            "collapsed icon button should be circular (use_glass={use_glass}, keep_icon={keep_icon}, w0={w0}, h0={h0})"
        );

        // Toggle open -> label expands monotonically to full pill width.
        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample(28.0, 28.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample(28.0, 28.0),
            PointerButton::Primary,
        )))?;

        let mut expand_widths = Vec::with_capacity(26);
        for step in 1..=26 {
            window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
            let _ = window.frame(size, RasterScale::ONE)?;
            window.frame_submitted()?;
            expand_widths.push(measured_size.get().unwrap().0);
        }
        for pair in expand_widths.windows(2) {
            assert!(
                pair[1] + 0.05 >= pair[0],
                "expanded width should stay monotonic: {:?}",
                expand_widths
            );
        }
        let expanded_w = *expand_widths.last().unwrap();
        assert!(
            expanded_w > w0 + 16.0,
            "revealed pill width ({expanded_w}) should exceed collapsed width ({w0})"
        );

        // Toggle closed -> collapses monotonically back to the initial circle.
        window.event(WindowEvent::Pointer(PointerInput::Down(
            sample(28.0, 28.0),
            PointerButton::Primary,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Up(
            sample(28.0, 28.0),
            PointerButton::Primary,
        )))?;

        let mut collapse_widths = Vec::with_capacity(26);
        for step in 27..=52 {
            window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
            let _ = window.frame(size, RasterScale::ONE)?;
            window.frame_submitted()?;
            collapse_widths.push(measured_size.get().unwrap().0);
        }
        for pair in collapse_widths.windows(2) {
            assert!(
                pair[1] <= pair[0] + 0.05,
                "collapsed width should decrease monotonically: {:?}",
                collapse_widths
            );
        }
        let recollapsed_w = *collapse_widths.last().unwrap();
        assert!(
            (recollapsed_w - w0).abs() <= 0.5,
            "re-collapsed width ({recollapsed_w}) should return to initial ({w0})"
        );
    }
    Ok(())
}

#[test]
fn action_button_separates_monotonically_without_bounce() -> Result<()> {
    let measured_width = Rc::new(Cell::new(0.0_f32));
    let seen_idle_again = Rc::new(Cell::new(false));
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component({
            let measured_width = Rc::clone(&measured_width);
            let seen_idle_again = Rc::clone(&seen_idle_again);
            move |cx| {
                let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
                let phase = cx.signal(ActionButtonPhase::Idle);
                let measure_cb = Rc::clone(&measured_width);
                let idle_cb = Rc::clone(&seen_idle_again);
                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .bg(rgb(0xf1f5f9))
                        .p(px(16.0))
                        .flex()
                        .flex_col()
                        .items_start()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .paint(move |paint_cx| {
                                    measure_cb.set(paint_cx.size.width.get());
                                    if *paint_cx.read(phase)? == ActionButtonPhase::Idle {
                                        idle_cb.set(true);
                                    }
                                    Ok(())
                                })
                                .child(
                                    ActionButton::new("Deploy Release", phase)
                                        .pending_label("Working")
                                        .success_label("Done")
                                        .variant("primary")
                                        .reset_after(Duration::from_millis(80))
                                        .on_action(move |cx| {
                                            cx.set(phase, ActionButtonPhase::Pending)
                                        }),
                                ),
                        )
                        .child(
                            Button::new("Complete")
                                .w(px(110.0))
                                .h(px(32.0))
                                .on_press(move |cx| cx.set(phase, ActionButtonPhase::Success)),
                        )
                        .into_element(),
                )
            }
        }),
        WindowBackground::Opaque,
    )?;

    let size = Size {
        width: px(340.0),
        height: px(160.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    let idle_w = measured_width.get();
    assert!(idle_w > 0.0);

    // Click ActionButton -> Pending, merge droplet into pill.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(40.0, 32.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(40.0, 32.0),
        PointerButton::Primary,
    )))?;
    for step in 1..=20 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }

    // Complete -> Success, wait past reset_after (80ms) and verify monotonic separation back to Idle.
    seen_idle_again.set(false);
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(40.0, 80.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(40.0, 80.0),
        PointerButton::Primary,
    )))?;

    let mut sep_widths = Vec::new();
    for step in 21..=68 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
        if seen_idle_again.get() {
            sep_widths.push(measured_width.get());
        }
    }

    assert!(
        seen_idle_again.get(),
        "reset_after should transition ActionButton back to Idle"
    );
    assert!(
        sep_widths.len() >= 10,
        "expected multiple separation frames after Idle transition"
    );
    for pair in sep_widths.windows(2) {
        assert!(
            pair[1] + 0.15 >= pair[0],
            "ActionButton separation width oscillated: {:?}",
            sep_widths
        );
    }
    let settled_w = *sep_widths.last().unwrap();
    assert!(
        (settled_w - idle_w).abs() <= 1.0,
        "ActionButton should settle back near initial idle width (idle={idle_w}, settled={settled_w})"
    );
    Ok(())
}

#[test]
fn button_reveal_label_on_hover_expands_on_enter_and_collapses_on_leave() -> Result<()> {
    for (use_glass, keep_icon) in [(false, true), (true, true), (true, false)] {
        let measured_size = Rc::new(Cell::new(None::<(f32, f32)>));
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component({
                let measured_size = Rc::clone(&measured_size);
                move |cx| {
                    let theme: Rc<dyn WidgetTheme> = if use_glass {
                        Rc::new(LiquidGlassTheme::light())
                    } else {
                        Rc::new(NeutralTheme::light())
                    };
                    let runtime = WidgetThemeRuntime::from_rc(cx, theme);
                    let measure_cb = Rc::clone(&measured_size);
                    provide_widget_theme(
                        runtime,
                        div()
                            .w_full()
                            .h_full()
                            .bg(rgb(0xf1f5f9))
                            .p(px(16.0))
                            .flex()
                            .flex_row()
                            .items_start()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .paint(move |paint_cx| {
                                        measure_cb.set(Some((
                                            paint_cx.size.width.get(),
                                            paint_cx.size.height.get(),
                                        )));
                                        Ok(())
                                    })
                                    .child(
                                        Button::new("Snooze")
                                            .icon(BuiltinIcon::Calendar)
                                            .reveal_label_on_hover(true)
                                            .reveal_keep_icon(keep_icon),
                                    ),
                            )
                            .into_element(),
                    )
                }
            }),
            WindowBackground::Opaque,
        )?;

        let size = Size {
            width: px(280.0),
            height: px(100.0),
        };
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;

        let (w0, h0) = measured_size
            .get()
            .expect("initial hover-reveal button bounds should be painted");
        assert!(
            (w0 - h0).abs() <= 1.5,
            "resting hover-reveal button should be circular (use_glass={use_glass}, keep_icon={keep_icon}, w0={w0}, h0={h0})"
        );

        // Pointer enter -> label reveals and button expands monotonically.
        window.event(WindowEvent::Pointer(PointerInput::Move(sample(28.0, 28.0))))?;

        let mut expand_widths = Vec::with_capacity(26);
        for step in 1..=26 {
            window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
            let _ = window.frame(size, RasterScale::ONE)?;
            window.frame_submitted()?;
            expand_widths.push(measured_size.get().unwrap().0);
        }
        for pair in expand_widths.windows(2) {
            assert!(
                pair[1] + 0.05 >= pair[0],
                "hover-expanded width should stay monotonic: {:?}",
                expand_widths
            );
        }
        let expanded_w = *expand_widths.last().unwrap();
        assert!(
            expanded_w > w0 + 16.0,
            "hover-expanded width ({expanded_w}) should exceed collapsed width ({w0})"
        );

        // Pointer leave -> button collapses monotonically back to circular icon.
        window.event(WindowEvent::Pointer(PointerInput::Move(sample(
            240.0, 80.0,
        ))))?;

        let mut collapse_widths = Vec::with_capacity(26);
        for step in 27..=52 {
            window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
            let _ = window.frame(size, RasterScale::ONE)?;
            window.frame_submitted()?;
            collapse_widths.push(measured_size.get().unwrap().0);
        }
        for pair in collapse_widths.windows(2) {
            assert!(
                pair[1] <= pair[0] + 0.05,
                "hover-collapsed width should decrease monotonically: {:?}",
                collapse_widths
            );
        }
        let recollapsed_w = *collapse_widths.last().unwrap();
        assert!(
            (recollapsed_w - w0).abs() <= 0.5,
            "re-collapsed width ({recollapsed_w}) should return to initial ({w0})"
        );
    }
    Ok(())
}

#[test]
fn slide_to_confirm_bare_track_collapses_shows_status_and_reopens_before_homing() -> Result<()> {
    let phase_seen = Rc::new(Cell::new(SlideToConfirmPhase::Idle));
    let confirms = Rc::new(Cell::new(0_usize));
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component({
            let phase_seen = Rc::clone(&phase_seen);
            let confirms = Rc::clone(&confirms);
            move |cx| {
                let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::dark());
                let phase = cx.signal(SlideToConfirmPhase::Idle);
                let stop_icon = IconSource::custom(|icon_cx, _cx| {
                    let color = icon_cx.color;
                    div()
                        .w(icon_cx.size.clone())
                        .h(icon_cx.size.clone())
                        .paint(move |paint_cx| {
                            let fg = *paint_cx.read(color)?;
                            paint_cx.fill_rounded_rect(
                                Origin::default(),
                                paint_cx.size,
                                px(6.0),
                                fg,
                            )
                        })
                        .into_element()
                });
                let seen_paint = Rc::clone(&phase_seen);
                let confirms_cb = Rc::clone(&confirms);
                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .bg(rgb(0x111111))
                        .p(px(20.0))
                        .paint(move |paint_cx| {
                            seen_paint.set(*paint_cx.read(phase)?);
                            Ok(())
                        })
                        .child(
                            SlideToConfirm::new("Slide to stop", phase)
                                .fill(false)
                                .variant("neutral")
                                .track_height(px(72.0))
                                .icon(stop_icon)
                                .success_label("Stopped")
                                .reset_after(Duration::from_millis(200))
                                .w(px(280.0))
                                .on_confirm(move |cx| {
                                    confirms_cb.set(confirms_cb.get() + 1);
                                    cx.set(phase, SlideToConfirmPhase::Success)
                                }),
                        )
                        .into_element(),
                )
            }
        }),
        WindowBackground::Opaque,
    )?;

    let size = Size {
        width: px(320.0),
        height: px(120.0),
    };
    let rest_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;

    // Clicking on the empty track away from the thumb must not start a slide.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(200.0, 56.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Move(sample(
        280.0, 56.0,
    ))))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(280.0, 56.0),
        PointerButton::Primary,
    )))?;
    assert_eq!(confirms.get(), 0);
    assert_eq!(phase_seen.get(), SlideToConfirmPhase::Idle);

    // Dragging the thumb to the right edge triggers confirmation synchronously on Move.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(56.0, 56.0),
        PointerButton::Primary,
    )))?;
    for (step, x) in [110.0_f32, 175.0, 235.0, 272.0].into_iter().enumerate() {
        window.event(WindowEvent::FrameReady(Duration::from_millis(
            (step as u64 + 1) * 16,
        )))?;
        window.event(WindowEvent::Pointer(PointerInput::Move(sample(x, 56.0))))?;
    }
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(272.0, 56.0),
        PointerButton::Primary,
    )))?;
    assert_eq!(confirms.get(), 1);

    // Advance enough frames for track collapse (`collapse > 0.99`) and success circle/status settle.
    let mut collapsed_rgba = Vec::new();
    for step in 5..=26 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        collapsed_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
        window.frame_submitted()?;
    }
    assert_eq!(phase_seen.get(), SlideToConfirmPhase::Success);
    assert_ne!(rest_rgba, collapsed_rgba);

    // Advance past `reset_after` (200ms) so track reopens cleanly before thumb returns home.
    for step in 27..=80 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    let reopened_rgba = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;
    assert_eq!(phase_seen.get(), SlideToConfirmPhase::Idle);
    assert_ne!(collapsed_rgba, reopened_rgba);
    Ok(())
}

#[test]
fn slide_to_confirm_drag_lens_refraction_stays_clean_over_contrasting_background() -> Result<()> {
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            let phase = cx.signal(SlideToConfirmPhase::Idle);

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xffc4d4))
                    .p(px(20.0))
                    .child(SlideToConfirm::new("Slide to unlock", phase).w(px(280.0)))
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = Size {
        width: px(320.0),
        height: px(100.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    // Press inside the resting thumb (`x = 20 + 4 + 20 = 44`, `y = 20 + 24 = 44`) and drag to
    // ~45% of `travel = 232px` (`x = 44 + 104 = 148`), keeping the pointer held so the clear lens
    // stays open during the CPU pixel check.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(44.0, 44.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Move(sample(
        148.0, 44.0,
    ))))?;

    let mut frame_rgba = Vec::new();
    for step in 1..=24 {
        window.event(WindowEvent::FrameReady(Duration::from_millis(step * 16)))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        frame_rgba = frame.rgba.as_chunks::<4>().0.to_vec();
        window.frame_submitted()?;
    }

    let w = 320_usize;
    let pixel = |x: usize, y: usize| frame_rgba[y * w + x];

    // Background above the track remains warm pink.
    let bg = pixel(148, 10);
    assert!(
        bg[0] > bg[2],
        "expected warm pink background above track, got {bg:?}"
    );

    // Mid-ring points (`r = 11px` around dragged thumb center `(148, 44)`, outside chevron and
    // well inside the `20px` fill cap) must remain strongly blue without inward pink bite or
    // strong magenta dispersion.
    for (name, (x, y)) in [
        ("top", (148, 33)),
        ("bottom", (148, 55)),
        ("right", (159, 44)),
        ("left", (137, 44)),
    ] {
        let px_rgba = pixel(x, y);
        assert!(
            px_rgba[2] > px_rgba[0].saturating_add(40),
            "{name} mid-ring pixel ({x}, {y}) lost blue saturation / pulled pink inward: {px_rgba:?}"
        );
    }

    Ok(())
}
