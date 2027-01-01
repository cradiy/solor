//! Unit & offscreen CPU rasterization tests for [`solor_liquid_glass::LiquidGlassTheme`].
use anyhow::Result;
use solor::{
    Fill, IntoElement, Length, SharedString, Styled, Ui, component, div,
    layout::Origin,
    platform::{WindowBackground, WindowEvent, WindowHandler},
    pointer::{Modifiers, PointerButton, PointerId, PointerInput, PointerKind, PointerSample},
    px,
    raster::{DeviceSize, RasterScale},
    rgb,
    style::Corners,
    text::TextInputState,
};
use solor_liquid_glass::{LiquidGlassTheme, dark_palette, light_palette};
use solor_render_cpu::CpuWindow;
use solor_widgets::{
    Accordion, AccordionItem, AccordionSpec, ActionButtonSpec, ActionButtonState, AppBarSpec,
    AppBarState, BackdropMotion, Badge, BadgeContent, BadgeSpec, Button, ButtonGroup,
    ButtonGroupItem, ButtonGroupSlot, ButtonGroupSpec, ButtonGroupState, ButtonSpec, ButtonState,
    Card, CardSpec, CardState, Checkbox, CheckboxSpec, CheckboxState, Checked, ControlSize,
    DateReelSpec, DialogSpec, Disclosure, DisclosureSpec, DisclosureState, FloatingToolbar,
    FocusRingStyle, InputSpec, InputState, MenuSpec, NavigationBar, NavigationBarItem,
    NavigationItemState, PopoverSpec, ProgressShape, ProgressSpec, ProgressState, RadioGroup,
    RadioOption, RadioSpec, RadioState, SearchBar, Segment, Segmented, SegmentedSpec, Select,
    SelectOption, SelectOptionState, SelectSpec, SelectTriggerState, SlideToConfirmSpec,
    SlideToConfirmState, Slider, SliderRange, SliderSpec, SliderState, Switch, SwitchSpec,
    SwitchState, Tab, TabItemState, Tabs, TabsSpec, TagSpec, TagState, TextInput, ThemeMode, Toast,
    ToastHandle, ToastHost, ToastKind, ToastSpec, ToolbarItem, Tooltip, TooltipSpec, WidgetTheme,
    WidgetThemeRuntime, provide_widget_theme,
};

#[test]
fn liquid_glass_theme_resolves_glass_surfaces_and_preserves_calm_content() {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = LiquidGlassTheme::new(mode);
        assert_eq!(theme.name(), "liquid-glass");
        assert_eq!(theme.mode(), mode);

        // Floating chrome & overlays receive Liquid Glass backdrop + CPU filter.
        assert!(theme.floating_toolbar_style().backdrop.is_some());
        assert!(
            theme
                .app_bar_style(
                    AppBarSpec { variant: None },
                    AppBarState { scrolled: false }
                )
                .backdrop
                .is_some()
        );
        assert!(theme.navigation_bar_style().backdrop.is_some());
        assert!(
            theme
                .popover_style(PopoverSpec {
                    variant: None,
                    size: ControlSize::Md,
                })
                .backdrop
                .is_some()
        );
        assert!(
            theme
                .menu_style(MenuSpec {
                    variant: None,
                    size: ControlSize::Md,
                })
                .backdrop
                .is_some()
        );
        assert!(
            theme
                .dialog_style(DialogSpec {
                    variant: None,
                    size: ControlSize::Md,
                })
                .surface_backdrop
                .is_some()
        );

        // Buttons: regular, primary, clear, destructive have optical glass; ghost stays plain.
        for variant in [None, Some("primary"), Some("clear"), Some("destructive")] {
            let btn = theme.button_style(
                ButtonSpec {
                    variant,
                    size: ControlSize::Md,
                    full_width: false,
                    default_action: false,
                    has_label: true,
                    has_icon: false,
                },
                ButtonState::default(),
            );
            let bd = btn.backdrop.as_ref().expect("button glass backdrop");
            assert!(bd.cpu.is_some());
            assert_eq!(bd.scale, 1.0);
            assert_eq!(bd.motion, Some(BackdropMotion::jelly()));
            assert!(((bd.params[2].max(0.0) as u32) >> 4) & 31 > 0);
            assert!(bd.cursor_light_params.is_some());
            assert_eq!(btn.feedback.state_opacity, 0.0);
            assert!(btn.feedback.ripple.is_none());

            let hovered = theme.button_style(
                ButtonSpec {
                    variant,
                    size: ControlSize::Md,
                    full_width: false,
                    default_action: false,
                    has_label: true,
                    has_icon: false,
                },
                ButtonState {
                    hovered: true,
                    ..ButtonState::default()
                },
            );

            let pressed = theme.button_style(
                ButtonSpec {
                    variant,
                    size: ControlSize::Md,
                    full_width: false,
                    default_action: false,
                    has_label: true,
                    has_icon: false,
                },
                ButtonState {
                    pressed: true,
                    ..ButtonState::default()
                },
            );
            assert_eq!(
                pressed.backdrop.as_ref().unwrap().motion,
                Some(BackdropMotion::jelly())
            );
            assert_eq!(pressed.feedback.state_opacity, 0.0);
            assert!(pressed.feedback.ripple.is_none());
            assert_eq!(
                pressed.backdrop.as_ref().unwrap().params,
                hovered.backdrop.as_ref().unwrap().params
            );
        }
        let ghost = theme.button_style(
            ButtonSpec {
                variant: Some("ghost"),
                size: ControlSize::Md,
                full_width: false,
                default_action: false,
                has_label: true,
                has_icon: false,
            },
            ButtonState::default(),
        );
        assert!(ghost.backdrop.is_none());
        assert_eq!(ghost.border_width, px(0.0));
        assert_eq!(ghost.bg, Fill::Solid(solor::Rgba::new(0, 0, 0, 0)));

        let ghost_hovered = theme.button_style(
            ButtonSpec {
                variant: Some("ghost"),
                size: ControlSize::Md,
                full_width: false,
                default_action: false,
                has_label: true,
                has_icon: false,
            },
            ButtonState {
                hovered: true,
                ..ButtonState::default()
            },
        );
        assert!(ghost_hovered.backdrop.is_none());
        assert!(matches!(ghost_hovered.bg, Fill::Solid(c) if c.alpha > 0));

        // Cards: default outlined remains calm (no backdrop), elevated/glass carry glass backdrop.
        assert!(
            theme
                .card_style(
                    CardSpec {
                        variant: Some("outlined"),
                        interactive: false,
                    },
                    CardState::default(),
                )
                .backdrop
                .is_none()
        );
        assert!(
            theme
                .card_style(
                    CardSpec {
                        variant: Some("elevated"),
                        interactive: false,
                    },
                    CardState::default(),
                )
                .backdrop
                .is_some()
        );

        // Tactile sliding controls: Segmented & NavigationBar use concentric `.lens()` convex
        // droplets (`radius_bits == 126`) with foreground prism overlays, while Tabs uses a
        // standard `.pill()` refracting thumb lens (`radius_bits == 127`).
        let packed_radius_bits = |bd: &solor_widgets::SurfaceBackdrop| -> u32 {
            ((bd.params[1].max(0.0) as u32) >> 11) & 127
        };
        let seg = theme.segmented_style(
            SegmentedSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            false,
        );
        assert!(seg.backdrop.is_some());
        assert_eq!(seg.bg, Fill::Solid(solor::Rgba::new(0, 0, 0, 0)));
        assert!(seg.indicator_backdrop.is_none());
        assert!(seg.sliding_indicator);
        assert_eq!(seg.radius, px(999.0));
        let seg_lens = seg.indicator_lens_backdrop.as_ref().unwrap();
        assert_eq!(packed_radius_bits(seg_lens), 126);
        assert!(seg_lens.droplet_overlay.is_some());

        let nav = theme.navigation_bar_style();
        assert_eq!(nav.radius, px(999.0));
        assert!(nav.backdrop.is_some());
        assert!(nav.sliding_indicator);
        assert_eq!(
            packed_radius_bits(nav.indicator_lens_backdrop.as_ref().unwrap()),
            126
        );
        let nav_selected = theme.navigation_bar_item_style(NavigationItemState {
            selected: true,
            ..NavigationItemState::default()
        });
        assert_eq!(nav_selected.bg, Fill::Solid(solor::Rgba::new(0, 0, 0, 0)));
        assert_eq!(nav_selected.indicator_width, px(0.0));
        assert_eq!(nav_selected.indicator_height, px(0.0));
        assert!(!nav_selected.indicator_active);

        let sw_rest = theme.switch_style(
            SwitchSpec {
                variant: None,
                size: ControlSize::Md,
            },
            SwitchState::default(),
        );
        assert!(sw_rest.thumb_backdrop.is_none());
        assert_eq!(sw_rest.thumb_bg, Fill::Solid(rgb(0xffffff)));
        assert!(sw_rest.thumb_width.unwrap().get() > sw_rest.thumb_height.unwrap().get());
        assert!(sw_rest.thumb_lens_backdrop.as_ref().unwrap().scale >= 1.5);
        assert_eq!(
            packed_radius_bits(sw_rest.thumb_lens_backdrop.as_ref().unwrap()),
            127
        );

        let sw_pressed = theme.switch_style(
            SwitchSpec {
                variant: None,
                size: ControlSize::Md,
            },
            SwitchState {
                pressed: true,
                ..SwitchState::default()
            },
        );
        assert_eq!(sw_pressed.thumb_width, sw_rest.thumb_width);
        assert_eq!(sw_pressed.thumb_height, sw_rest.thumb_height);
        assert_eq!(sw_pressed.thumb_bg, Fill::Solid(rgb(0xffffff)));
        assert!(sw_pressed.thumb_lens_backdrop.as_ref().unwrap().scale >= 1.5);

        let sl_rest = theme.slider_style(
            SliderSpec {
                variant: None,
                size: ControlSize::Md,
                wavy: false,
            },
            SliderState::default(),
        );
        assert!(sl_rest.inset_thumb);
        assert!(sl_rest.thumb_backdrop.is_none());
        assert_eq!(sl_rest.thumb_bg, Fill::Solid(rgb(0xffffff)));
        assert!(sl_rest.thumb_width.get() > sl_rest.thumb_height.get());
        assert!(sl_rest.thumb_lens_backdrop.as_ref().unwrap().scale >= 1.6);
        assert_eq!(
            packed_radius_bits(sl_rest.thumb_lens_backdrop.as_ref().unwrap()),
            127
        );

        let sl_pressed = theme.slider_style(
            SliderSpec {
                variant: None,
                size: ControlSize::Md,
                wavy: false,
            },
            SliderState {
                pressed: true,
                ..SliderState::default()
            },
        );
        assert_eq!(sl_pressed.thumb_width, sl_rest.thumb_width);
        assert_eq!(sl_pressed.thumb_height, sl_rest.thumb_height);
        assert_eq!(sl_pressed.thumb_bg, Fill::Solid(rgb(0xffffff)));
        assert!(sl_pressed.thumb_lens_backdrop.as_ref().unwrap().scale >= 1.6);
    }

    let teal = rgb(0x14b8a6);
    let custom = LiquidGlassTheme::light().with_accent(teal);
    assert_eq!(custom.accent(), teal);
    assert_eq!(custom.palette().primary, teal);
}

#[test]
fn liquid_glass_theme_renders_flagship_widgets_offscreen_on_cpu_and_switches_live() -> Result<()> {
    fn render_flagship(mode: ThemeMode) -> Result<Vec<[u8; 4]>> {
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |cx| {
                let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::new(mode));
                let toolbar_sel = cx.signal(0_usize);
                let seg_sel = cx.signal(solor::SharedString::from("a"));
                let sw_checked = cx.signal(true);
                let slider_val = cx.signal(50.0_f64);

                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .relative()
                        .bg(rgb(0xf45d48))
                        .child(
                            div()
                                .w_full()
                                .h_full()
                                .p(px(16.0))
                                .flex_col()
                                .gap(px(12.0))
                                .child(FloatingToolbar::new(
                                    toolbar_sel,
                                    [
                                        ToolbarItem::new(0_usize, "Browse"),
                                        ToolbarItem::new(1_usize, "Edit"),
                                    ],
                                ))
                                .child(
                                    div()
                                        .flex_row()
                                        .gap(px(10.0))
                                        .items_center()
                                        .child(Button::new("Primary").variant("primary"))
                                        .child(Button::new("Glass"))
                                        .child(Switch::new(sw_checked)),
                                )
                                .child(
                                    Segmented::new(
                                        [Segment::new("a", "Day"), Segment::new("b", "Week")],
                                        seg_sel,
                                    )
                                    .w(Length::from(px(220.0))),
                                )
                                .child(
                                    Slider::new(slider_val)
                                        .range(SliderRange::new(0.0, 100.0, None).unwrap()),
                                )
                                .child(
                                    Card::new()
                                        .variant("elevated")
                                        .w(px(260.0))
                                        .h(px(64.0))
                                        .title("Glass Card"),
                                ),
                        )
                        .into_element(),
                )
            }),
            WindowBackground::Opaque,
        )?;

        let size = solor::layout::Size {
            width: px(360.0),
            height: px(280.0),
        };
        let frame = window.frame(size, RasterScale::ONE)?;
        assert_eq!(
            frame.size,
            DeviceSize {
                width: 360,
                height: 280,
            }
        );
        Ok(frame.rgba.as_chunks::<4>().0.to_vec())
    }

    let light_px = render_flagship(ThemeMode::Light)?;
    // Top-left padding exterior remains untouched backdrop color.
    assert_eq!(light_px[2 * 360 + 2], [0xf4, 0x5d, 0x48, 0xff]);
    // Inside the floating toolbar area (around x=30, y=30), Liquid Glass alters the red backdrop.
    assert_ne!(light_px[30 * 360 + 30], [0xf4, 0x5d, 0x48, 0xff]);

    let dark_px = render_flagship(ThemeMode::Dark)?;
    assert_ne!(dark_px[30 * 360 + 30], light_px[30 * 360 + 30]);

    // Verify live WidgetThemeRuntime replacement from Light to Dark increments revision & updates mode.
    let mut ui = Ui::new();
    let runtime = WidgetThemeRuntime::new(&mut ui.context(), LiquidGlassTheme::light());
    assert_eq!(
        ui.context().read(runtime.state_signal())?.theme.mode(),
        ThemeMode::Light
    );
    let initial_rev = ui.context().read(runtime.state_signal())?.revision;
    runtime.set(&mut ui.context(), LiquidGlassTheme::dark())?;
    let next_state = ui.context().read(runtime.state_signal())?.clone();
    assert_eq!(next_state.theme.mode(), ThemeMode::Dark);
    assert_eq!(next_state.revision, initial_rev + 1);
    Ok(())
}

#[test]
fn liquid_glass_theme_resolves_and_renders_milestone2_widgets() -> Result<()> {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = LiquidGlassTheme::new(mode);

        // Select trigger, popup, and options
        let sel_trigger = theme.select_trigger_style(
            SelectSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            SelectTriggerState::default(),
        );
        assert!(sel_trigger.backdrop.is_some());
        assert_eq!(sel_trigger.radius, px(999.0));
        let sel_disabled = theme.select_trigger_style(
            SelectSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            SelectTriggerState {
                disabled: true,
                ..SelectTriggerState::default()
            },
        );
        assert_eq!(sel_disabled.opacity, 1.0);
        assert!(
            theme
                .select_popup_style(SelectSpec {
                    variant: None,
                    size: ControlSize::Md,
                    full_width: false,
                })
                .backdrop
                .is_some()
        );
        let sel_opt = theme.select_option_style(
            SelectSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            SelectOptionState {
                selected: true,
                ..SelectOptionState::default()
            },
        );
        assert_eq!(sel_opt.radius, px(10.0));

        // Tooltip & Toast
        assert!(
            theme
                .tooltip_style(TooltipSpec { variant: None })
                .backdrop
                .is_some()
        );
        let toast = theme.toast_style(ToastSpec {
            kind: ToastKind::Success,
            variant: None,
            size: ControlSize::Md,
        });
        assert!(toast.backdrop.is_some());
        assert_eq!(toast.close_radius, px(999.0));

        // Tabs use a static frosted glass capsule track + standard `.pill()` sliding thumb lens.
        let tabs = theme.tabs_style(TabsSpec {
            variant: None,
            size: ControlSize::Md,
        });
        assert!(tabs.sliding_indicator);
        assert!(tabs.list_backdrop.is_some());
        let tabs_lens = tabs
            .indicator_lens_backdrop
            .as_ref()
            .expect("tabs lens backdrop");
        assert_eq!(((tabs_lens.params[1].max(0.0) as u32) >> 11) & 127, 127);
        assert_eq!(tabs.panel_bg, Fill::Solid(solor::Rgba::new(0, 0, 0, 0)));
        assert_eq!(tabs.panel_border_width, px(0.0));
        let tab_item = theme.tab_item_style(
            TabsSpec {
                variant: None,
                size: ControlSize::Md,
            },
            TabItemState {
                selected: true,
                ..TabItemState::default()
            },
        );
        assert_eq!(tab_item.indicator_height, px(0.0));

        // Reference-matched Row 3 widgets (SearchBar/TextInput, Checkbox/Radio caps, Badge,
        // ButtonGroup, Disclosure/Accordion) get Liquid Glass; Tag & Progress stay non-glass.
        let search_input = theme.input_style(
            InputSpec {
                variant: Some("search_bar"),
                size: ControlSize::Md,
                multiline: false,
                full_width: false,
            },
            InputState::default(),
        );
        assert_eq!(search_input.radius, Corners::all(px(999.0)));
        let search_bd = search_input
            .backdrop
            .as_ref()
            .expect("single-line search bar should expose field glass backdrop");
        assert!(search_bd.cursor_light_params.is_none());
        assert!(search_bd.motion.is_none());

        let search_focused = theme.input_style(
            InputSpec {
                variant: Some("search_bar"),
                size: ControlSize::Md,
                multiline: false,
                full_width: false,
            },
            InputState {
                focused: true,
                ..InputState::default()
            },
        );
        assert!(
            search_focused
                .backdrop
                .as_ref()
                .expect("focused search bar backdrop")
                .cursor_light_params
                .is_none()
        );

        let text_area = theme.input_style(
            InputSpec {
                variant: None,
                size: ControlSize::Md,
                multiline: true,
                full_width: false,
            },
            InputState::default(),
        );
        assert!(text_area.backdrop.is_none());

        let checkbox_on = theme.checkbox_style(
            CheckboxSpec {
                variant: None,
                size: ControlSize::Md,
            },
            CheckboxState {
                checked: Checked::Checked,
                ..CheckboxState::default()
            },
        );
        let cap_bd = checkbox_on
            .cap_backdrop
            .as_ref()
            .expect("checkbox should expose overhanging clear glass cap");
        assert!((cap_bd.scale - 1.20).abs() < 1e-4);
        assert!(cap_bd.cursor_light_params.is_some());
        assert!(
            theme
                .checkbox_style(
                    CheckboxSpec {
                        variant: None,
                        size: ControlSize::Md,
                    },
                    CheckboxState {
                        disabled: true,
                        ..CheckboxState::default()
                    },
                )
                .cap_backdrop
                .is_none()
        );

        let radio_on = theme.radio_style(
            RadioSpec {
                variant: None,
                size: ControlSize::Md,
            },
            RadioState {
                selected: true,
                ..RadioState::default()
            },
        );
        let radio_cap = radio_on
            .cap_backdrop
            .as_ref()
            .expect("radio should expose overhanging clear glass cap");
        assert!((radio_cap.scale - 1.20).abs() < 1e-4);
        assert!(radio_cap.cursor_light_params.is_some());

        let badge = theme.badge_style(BadgeSpec {
            variant: Some("primary"),
            size: ControlSize::Md,
        });
        assert!(
            badge
                .backdrop
                .as_ref()
                .is_some_and(|b| b.cursor_light_params.is_none())
        );

        let group_chrome = theme.button_group_chrome();
        let group_bd = group_chrome
            .backdrop
            .as_ref()
            .expect("button group should share a single glass pill body");
        assert_eq!(group_bd.motion, Some(BackdropMotion::jelly()));
        assert!(group_chrome.separator_height.get() > 0.0);
        let group_item = theme.button_group_item_style(
            ButtonGroupSpec {
                variant: None,
                size: ControlSize::Md,
                connected_group: true,
                slot: ButtonGroupSlot::First,
            },
            ButtonGroupState {
                selected: true,
                ..ButtonGroupState::default()
            },
        );
        assert_eq!(group_item.border_width, px(0.0));
        assert_eq!(group_item.radius, Corners::all(px(999.0)));

        let disclosure = theme.disclosure_style(
            DisclosureSpec {
                variant: None,
                size: ControlSize::Md,
            },
            DisclosureState::default(),
        );
        assert_eq!(disclosure.root_border_width, px(0.0));
        assert!(
            disclosure
                .root_backdrop
                .as_ref()
                .is_some_and(|b| b.cursor_light_params.is_none())
        );
        assert!(
            theme
                .disclosure_style(
                    DisclosureSpec {
                        variant: Some("ghost"),
                        size: ControlSize::Md,
                    },
                    DisclosureState::default(),
                )
                .root_backdrop
                .is_none()
        );

        let acc = theme.accordion_style(AccordionSpec {
            variant: Some("bordered"),
            size: ControlSize::Md,
        });
        assert!(acc.backdrop.is_none());
        assert_eq!(acc.gap, px(10.0));
        let acc_item = theme.accordion_item_style(
            AccordionSpec {
                variant: Some("card"),
                size: ControlSize::Md,
            },
            DisclosureState::default(),
        );
        assert_eq!(acc_item.item_border_width, px(0.0));
        assert!(
            acc_item
                .item_backdrop
                .as_ref()
                .is_some_and(|b| b.cursor_light_params.is_none())
        );

        let base = solor_neutral::NeutralTheme::new(mode).with_palette(|pal| {
            *pal = match mode {
                ThemeMode::Light => light_palette(theme.accent()),
                ThemeMode::Dark => dark_palette(theme.accent()),
            };
        });
        assert_eq!(
            theme.tag_style(
                TagSpec {
                    variant: Some("primary"),
                    size: ControlSize::Md,
                    interactive: true,
                    pill: true,
                },
                TagState::default(),
            ),
            base.tag_style(
                TagSpec {
                    variant: Some("primary"),
                    size: ControlSize::Md,
                    interactive: true,
                    pill: true,
                },
                TagState::default(),
            )
        );
        assert_eq!(
            theme.progress_style(
                ProgressSpec {
                    variant: None,
                    size: ControlSize::Md,
                    shape: ProgressShape::Bar,
                },
                ProgressState::default(),
            ),
            base.progress_style(
                ProgressSpec {
                    variant: None,
                    size: ControlSize::Md,
                    shape: ProgressShape::Bar,
                },
                ProgressState::default(),
            )
        );
    }

    fn render_m2(mode: ThemeMode) -> Result<Vec<[u8; 4]>> {
        let mut window = CpuWindow::mount_with_background(
            Ui::new(),
            component(move |cx| {
                let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::new(mode));
                let tab_sel = cx.signal(SharedString::from("one"));
                let sel_val = cx.signal(SharedString::from("alpha"));
                let sel_open = cx.signal(true);
                let toast_handle = ToastHandle::new(cx);
                let _ = toast_handle.show(Toast::new("Glass saved").kind(ToastKind::Success), cx);

                provide_widget_theme(
                    runtime,
                    div()
                        .w_full()
                        .h_full()
                        .relative()
                        .bg(rgb(0x3b82f6))
                        .p(px(16.0))
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            Tabs::new(
                                [
                                    Tab::new("one", "Overview").panel(div().child("Panel 1")),
                                    Tab::new("two", "Details").panel(div().child("Panel 2")),
                                ],
                                tab_sel,
                            )
                            .transition_duration(std::time::Duration::ZERO),
                        )
                        .child(
                            div()
                                .flex_row()
                                .gap(px(10.0))
                                .items_center()
                                .child(
                                    Select::new(
                                        sel_val,
                                        vec![
                                            SelectOption::new("alpha", "Alpha"),
                                            SelectOption::new("beta", "Beta"),
                                        ],
                                    )
                                    .open(sel_open)
                                    .w(Length::from(px(140.0))),
                                )
                                .child(Tooltip::new(
                                    "Glass hint",
                                    Button::new("Hint").variant("ghost"),
                                )),
                        )
                        .child(ToastHost::new(toast_handle))
                        .into_element(),
                )
            }),
            WindowBackground::Opaque,
        )?;

        let size = solor::layout::Size {
            width: px(520.0),
            height: px(420.0),
        };
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            16,
        )))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        assert_eq!(
            frame.size,
            DeviceSize {
                width: 520,
                height: 420,
            }
        );
        Ok(frame.rgba.as_chunks::<4>().0.to_vec())
    }

    let light_px = render_m2(ThemeMode::Light)?;
    let dark_px = render_m2(ThemeMode::Dark)?;
    assert_eq!(light_px[2 * 520 + 2], [0x3b, 0x82, 0xf6, 0xff]);
    // Inside the top-left Tabs glass capsule (x=40, y=30).
    assert_ne!(light_px[30 * 520 + 40], [0x3b, 0x82, 0xf6, 0xff]);
    assert_ne!(dark_px[30 * 520 + 40], light_px[30 * 520 + 40]);
    Ok(())
}

#[test]
#[ignore = "release-profile offscreen CPU frame benchmark"]
fn showcase_cpu_scroll_and_popover_benchmark() -> Result<()> {
    use solor::{
        Instant, ScrollHandle, color_stop, layout::Origin, linear_gradient, pointer::ScrollDelta,
        rgba, style::BoxShadow, text,
    };
    use solor_widgets::{
        AppBar, BuiltinIcon, DropdownMenu, MenuItem, NavigationBar, NavigationBarItem, Popover,
    };
    use std::rc::Rc;

    let scale = RasterScale(2.0);
    let size = solor::layout::Size {
        width: px(1100.0),
        height: px(820.0),
    };

    let build_scene = |scroll_handle: Option<ScrollHandle>, drive_popover: bool| {
        component(move |cx| {
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            let fg = rgb(0x0f172a);
            let muted = rgb(0x475569);
            let toolbar = cx.signal(0_usize);
            let seg = cx.signal(SharedString::from("optics"));
            let sw1 = cx.signal(true);
            let sw2 = cx.signal(true);
            let pop_rim = cx.signal(true);
            let s1 = cx.signal(62.0);
            let s2 = cx.signal(45.0);
            let sel = cx.signal(SharedString::from("regular"));
            let tabs_sel = cx.signal(SharedString::from("elevated"));
            let nav = cx.signal(0_usize);
            let pop_open = cx.signal(false);
            let active_driver = cx.signal(drive_popover);

            let bg = div()
                .absolute()
                .inset(px(0.0))
                .paint(move |pcx| {
                    let w = pcx.size.width.get();
                    let h = pcx.size.height.get();
                    let grad = linear_gradient(
                        135.0,
                        [
                            color_stop(rgb(0xffe6cc), 0.0),
                            color_stop(rgb(0xfbc2eb), 0.45),
                            color_stop(rgb(0xa6c1ee), 1.0),
                        ],
                    )?;
                    pcx.fill(pcx.size, grad);
                    pcx.fill_circle(
                        Origin {
                            x: px(w * 0.14),
                            y: px(h * 0.28),
                        },
                        px(h * 0.28),
                        rgba(0xff6b6b8c),
                    )?;
                    pcx.fill_circle(
                        Origin {
                            x: px(w * 0.52),
                            y: px(h * 0.48),
                        },
                        px(h * 0.30),
                        rgba(0x007aff8c),
                    )?;
                    pcx.fill_circle(
                        Origin {
                            x: px(w * 0.86),
                            y: px(h * 0.26),
                        },
                        px(h * 0.25),
                        rgba(0x38bdf89c),
                    )?;
                    pcx.fill_circle(
                        Origin {
                            x: px(w * 0.78),
                            y: px(h * 0.80),
                        },
                        px(h * 0.26),
                        rgba(0xfacc158c),
                    )?;
                    for i in 0..24 {
                        let y = h * 0.04 + i as f32 * 32.0;
                        let pts: Rc<[Origin]> = [
                            Origin {
                                x: px(-24.0),
                                y: px(y),
                            },
                            Origin {
                                x: px(w + 24.0),
                                y: px(y - 84.0),
                            },
                        ]
                        .into();
                        pcx.stroke_polyline(pts, px(2.0), rgba(0x0f172a14))?;
                    }
                    Ok(())
                })
                .child(
                    div().absolute().left(px(36.0)).top(px(164.0)).child(
                        text("LIQUID GLASS · OPTICAL MATERIAL SYSTEM")
                            .text_size(px(34.0))
                            .font_weight(800)
                            .text_color(rgba(0x8899aa2c)),
                    ),
                );

            let cards = || {
                let row1 = div()
                    .w_full()
                    .flex_row()
                    .gap(px(16.0))
                    .items_stretch()
                    .child(
                        Card::new()
                            .variant("glass")
                            .flex_1()
                            .title("Action Pills & Buttons")
                            .subtitle("Tinted, Regular, Clear, Destructive & Ghost chrome")
                            .child(
                                div()
                                    .flex_row()
                                    .flex_wrap()
                                    .gap(px(10.0))
                                    .child(Button::new("Primary").variant("primary"))
                                    .child(Button::new("Regular"))
                                    .child(Button::new("Clear").variant("clear"))
                                    .child(Button::new("Destructive").variant("destructive"))
                                    .child(Button::new("Ghost").variant("ghost"))
                                    .child(Button::new("Disabled").disabled(true)),
                            ),
                    )
                    .child(
                        Card::new()
                            .variant("glass")
                            .flex_1()
                            .title("Sliding & Tactile Controls")
                            .subtitle("Click or drag tabs; hold Switch/Slider")
                            .child(
                                Segmented::new(
                                    [
                                        Segment::new("overview", "Overview"),
                                        Segment::new("optics", "Optics"),
                                        Segment::new("motion", "Motion"),
                                        Segment::new("glass", "Glass"),
                                    ],
                                    seg,
                                )
                                .full_width(true),
                            )
                            .child(
                                div()
                                    .flex_row()
                                    .gap(px(20.0))
                                    .child(Switch::new(sw1).label("Auto Frost"))
                                    .child(Switch::new(sw2).label("Specular Rim")),
                            )
                            .child(
                                Slider::new(s1)
                                    .w_full()
                                    .range(SliderRange::new(0.0, 100.0, None).unwrap()),
                            )
                            .child(
                                Slider::new(s2)
                                    .w_full()
                                    .range(SliderRange::new(0.0, 100.0, None).unwrap()),
                            ),
                    );

                let row2 = div()
                    .w_full()
                    .flex_row()
                    .gap(px(16.0))
                    .items_stretch()
                    .child(
                        Card::new()
                            .variant("glass")
                            .flex_1()
                            .title("Toolbars & Glass Overlays")
                            .subtitle("Toolbar, Popover, Menu, Dropdown, Select, Tooltip & Dialog")
                            .child(FloatingToolbar::new(
                                toolbar,
                                [
                                    ToolbarItem::new(0_usize, "Inspect").icon(BuiltinIcon::Search),
                                    ToolbarItem::new(1_usize, "Visible").icon(BuiltinIcon::Eye),
                                    ToolbarItem::new(2_usize, "Confirm").icon(BuiltinIcon::Check),
                                ],
                            ))
                            .child(
                                div()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .items_start()
                                    .child(
                                        Popover::new("Glass Popover", move |_| {
                                            div()
                                                .w(px(240.0))
                                                .flex_col()
                                                .gap(px(10.0))
                                                .child(
                                                    text("Floating popovers inherit frosted Liquid Glass.")
                                                        .text_size(px(13.0))
                                                        .text_color(muted),
                                                )
                                                .child(Switch::new(pop_rim).label("Keep specular rim"))
                                                .child(Button::new("Done").variant("primary"))
                                        })
                                        .open(pop_open)
                                        .title("Optical Inspector")
                                        .description("Light & Dark adaptive surface"),
                                    )
                                    .child(Button::new("Open Dialog").variant("clear")),
                            )
                            .child(
                                div()
                                    .flex_row()
                                    .gap(px(10.0))
                                    .child(DropdownMenu::new("Glass Menu", vec![MenuItem::action("Apply", |_| Ok(()))]))
                                    .child(
                                        Select::new(
                                            sel,
                                            vec![
                                                SelectOption::new("regular", "Regular Glass"),
                                                SelectOption::new("clear", "Clear Optical"),
                                            ],
                                        )
                                        .w(Length::from(px(176.0))),
                                    ),
                            ),
                    )
                    .child(
                        Card::new()
                            .variant("glass")
                            .flex_1()
                            .title("Tabs & Surface Hierarchy")
                            .subtitle("Floating glass capsule tabs")
                            .child(Tabs::new(
                                [
                                    Tab::new("elevated", "Elevated Glass").panel(
                                        Card::new().variant("elevated").title("Elevated").child(
                                            text("Floating containers use Regular frost.").text_color(fg),
                                        ),
                                    ),
                                    Tab::new("calm", "Calm Content").panel(div().child("Calm")),
                                ],
                                tabs_sel,
                            )),
                    );

                let mut col = div()
                    .w_full()
                    .flex_col()
                    .gap(px(16.0))
                    .child(row1)
                    .child(row2);
                if scroll_handle.is_some() {
                    col = col.child(
                        Card::new()
                            .variant("glass")
                            .h(px(360.0))
                            .title("Scroll Extension Card")
                            .child(
                                text("Forces overflow height for realistic scrolling.")
                                    .text_color(fg),
                            ),
                    );
                }
                col
            };

            let mut scrollport = div().flex_1().min_h(px(0.0)).w_full().overflow_y_scroll();
            if let Some(ref handle) = scroll_handle {
                scrollport = scrollport.track_scroll(handle);
            }
            scrollport = scrollport.child(cards());

            let dock_shadows: Rc<[BoxShadow]> =
                Rc::from([BoxShadow::new(px(0.0), px(10.0), rgba(0x00000028)).blur(px(26.0))]);

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .overflow_hidden()
                    .on_frame_when(active_driver, move |now, cx| {
                        let ms = now.as_millis();
                        if (32..512).contains(&ms) {
                            if !*cx.read(pop_open)? {
                                cx.set(pop_open, true)?;
                            }
                        } else if ms >= 512 && *cx.read(pop_open)? {
                            cx.set(pop_open, false)?;
                            cx.set(active_driver, false)?;
                        }
                        Ok(())
                    })
                    .child(bg)
                    .child(
                        div()
                            .w_full()
                            .h_full()
                            .flex_col()
                            .p(px(20.0))
                            .gap(px(16.0))
                            .child(AppBar::new("Solor · Liquid Glass").safe_area(false))
                            .child(scrollport)
                            .child(
                                div().w_full().flex_row().justify_center().child(
                                    NavigationBar::new(
                                        nav,
                                        [
                                            NavigationBarItem::new(0_usize, "Showcase"),
                                            NavigationBarItem::new(1_usize, "Controls"),
                                            NavigationBarItem::new(2_usize, "Overlays"),
                                            NavigationBarItem::new(3_usize, "Hierarchy"),
                                        ],
                                    )
                                    .safe_area(false)
                                    .w(px(420.0))
                                    .shadow(dock_shadows),
                                ),
                            ),
                    ),
            )
        })
    };

    // 1. Scroll benchmark (15 consecutive frames)
    let scroll_handle = ScrollHandle::new();
    let mut scroll_win = CpuWindow::mount_with_background(
        Ui::new(),
        build_scene(Some(scroll_handle.clone()), false),
        WindowBackground::Opaque,
    )?;
    let t0 = Instant::now();
    let _ = scroll_win.frame(size, scale)?;
    let init_ms = t0.elapsed().as_secs_f64() * 1000.0;
    scroll_win.frame_submitted()?;

    let mut scroll_times = Vec::with_capacity(15);
    for step in 1..=15 {
        scroll_handle.scroll_by(ScrollDelta {
            x: px(0.0),
            y: px(16.0),
        })?;
        scroll_win.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let ts = Instant::now();
        let _ = scroll_win.frame(size, scale)?;
        scroll_times.push(ts.elapsed().as_secs_f64() * 1000.0);
        scroll_win.frame_submitted()?;
    }
    let scroll_f1 = scroll_times[0];
    let mut steady_scroll = scroll_times[1..].to_vec();
    steady_scroll.sort_by(f64::total_cmp);
    let scroll_median = steady_scroll[steady_scroll.len() / 2];
    let scroll_max = scroll_times.iter().copied().fold(0.0_f64, f64::max);

    // 2. Popover open & close across Open Dialog benchmark
    let mut pop_win = CpuWindow::mount_with_background(
        Ui::new(),
        build_scene(None, true),
        WindowBackground::Opaque,
    )?;
    let _ = pop_win.frame(size, scale)?;
    pop_win.frame_submitted()?;
    // Settle initial warm frame
    pop_win.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        16,
    )))?;
    let _ = pop_win.frame(size, scale)?;
    pop_win.frame_submitted()?;

    let mut open_times = Vec::with_capacity(30);
    for step in 2..32 {
        pop_win.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let ts = Instant::now();
        let _ = pop_win.frame(size, scale)?;
        open_times.push(ts.elapsed().as_secs_f64() * 1000.0);
        pop_win.frame_submitted()?;
    }
    let mut close_times = Vec::with_capacity(30);
    for step in 32..62 {
        pop_win.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let ts = Instant::now();
        let _ = pop_win.frame(size, scale)?;
        close_times.push(ts.elapsed().as_secs_f64() * 1000.0);
        pop_win.frame_submitted()?;
    }

    let mut open_sorted = open_times.clone();
    open_sorted.sort_by(f64::total_cmp);
    let open_median = open_sorted[open_sorted.len() / 2];
    let open_max = open_times.iter().copied().fold(0.0_f64, f64::max);

    let mut close_sorted = close_times.clone();
    close_sorted.sort_by(f64::total_cmp);
    let close_median = close_sorted[close_sorted.len() / 2];
    let close_max = close_times.iter().copied().fold(0.0_f64, f64::max);

    eprintln!(
        "CPU 2200x1640 showcase benchmark:\n\
         - initial frame: {init_ms:.2} ms\n\
         - scroll (15 frames): f1={scroll_f1:.2} ms, steady_median={scroll_median:.2} ms, max={scroll_max:.2} ms\n\
         - popover open (30 frames): median={open_median:.2} ms, max={open_max:.2} ms\n\
         - popover close (30 frames): median={close_median:.2} ms, max={close_max:.2} ms"
    );
    Ok(())
}

#[test]
fn button_edges_track_cursor_hover_while_cards_stay_static() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    fn luma(px: [u8; 4]) -> f32 {
        0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])
    }

    fn rim_peak(
        buf: &[[u8; 4]],
        xs: std::ops::RangeInclusive<usize>,
        ys: std::ops::RangeInclusive<usize>,
    ) -> f32 {
        let mut best = 0.0_f32;
        for y in ys {
            for x in xs.clone() {
                best = best.max(luma(buf[y * 320 + x]));
            }
        }
        best
    }

    // Card surfaces stay static (studio light only, no cursor-light repaint churn).
    let card_style = LiquidGlassTheme::light().card_style(
        CardSpec {
            variant: Some("elevated"),
            interactive: false,
        },
        CardState::default(),
    );
    assert!(
        card_style
            .backdrop
            .as_ref()
            .is_some_and(|b| b.cursor_light_params.is_none())
    );

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .bg(rgb(0x4b5563))
                    .child(
                        div()
                            .absolute()
                            .left(px(90.0))
                            .top(px(68.0))
                            .w(px(140.0))
                            .h(px(44.0))
                            .child(Button::new("Glass").w(px(140.0)).h(px(44.0))),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(320.0),
        height: px(180.0),
    };

    let resting_px = {
        let resting_frame = window.frame(size, RasterScale::ONE)?;
        resting_frame.rgba.as_chunks::<4>().0.to_vec()
    };
    window.frame_submitted()?;

    // Hover right half of the glass button: rim highlights are disabled so edges stay symmetric.
    window.event(WindowEvent::Pointer(PointerInput::Move(sample(
        215.0, 90.0,
    ))))?;
    let (right_edge_when_right, left_edge_when_right) = {
        let right_frame = window.frame(size, RasterScale::ONE)?;
        let right_px = right_frame.rgba.as_chunks::<4>().0;
        (
            rim_peak(right_px, 226..=231, 86..=94),
            rim_peak(right_px, 89..=94, 86..=94),
        )
    };
    window.frame_submitted()?;

    // Hover left half of the glass button.
    window.event(WindowEvent::Pointer(PointerInput::Move(sample(
        105.0, 90.0,
    ))))?;
    let (right_edge_when_left, left_edge_when_left) = {
        let left_frame = window.frame(size, RasterScale::ONE)?;
        let left_px = left_frame.rgba.as_chunks::<4>().0;
        (
            rim_peak(left_px, 226..=231, 86..=94),
            rim_peak(left_px, 89..=94, 86..=94),
        )
    };
    window.frame_submitted()?;

    assert!(
        right_edge_when_right > right_edge_when_left + 4.0,
        "right edge should brighten when cursor aims right: when_right={right_edge_when_right:.1}, when_left={right_edge_when_left:.1}"
    );
    assert!(
        left_edge_when_left > left_edge_when_right + 4.0,
        "left edge should brighten when cursor aims left: when_left={left_edge_when_left:.1}, when_right={left_edge_when_right:.1}"
    );

    // Leaving the window returns cleanly to the exact resting state.
    window.event(WindowEvent::Pointer(PointerInput::Leave(PointerId(1))))?;
    let after_leave_px = {
        let after_leave = window.frame(size, RasterScale::ONE)?;
        after_leave.rgba.as_chunks::<4>().0.to_vec()
    };
    window.frame_submitted()?;
    assert_eq!(after_leave_px, resting_px);

    Ok(())
}

#[test]
fn tabs_item_style_keeps_constant_weight_and_aligned_lens_highlight() -> Result<()> {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = LiquidGlassTheme::new(mode);
        let pal = theme.palette();
        let spec = TabsSpec {
            variant: None,
            size: ControlSize::Md,
        };
        let selected = theme.tab_item_style(
            spec,
            TabItemState {
                selected: true,
                ..TabItemState::default()
            },
        );
        let hovered = theme.tab_item_style(
            spec,
            TabItemState {
                hovered: true,
                ..TabItemState::default()
            },
        );
        let unselected = theme.tab_item_style(spec, TabItemState::default());

        assert_eq!(selected.font_weight, 600);
        assert_eq!(hovered.font_weight, 600);
        assert_eq!(unselected.font_weight, 600);
        assert_eq!(selected.indicator_height, px(0.0));
        assert_eq!(selected.fg, pal.foreground);
        assert_eq!(unselected.fg, pal.foreground_secondary);
    }

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let sel = cx.signal(SharedString::from("elevated"));
            let trigger_switch = cx.signal(true);
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xe8eef6))
                    .p(px(20.0))
                    .on_frame_when(trigger_switch, move |now, cx| {
                        if now >= std::time::Duration::from_millis(24) {
                            cx.set(sel, SharedString::from("calm"))?;
                            cx.set(trigger_switch, false)?;
                        }
                        Ok(())
                    })
                    .child(Tabs::new(
                        [
                            Tab::new("elevated", "Elevated Glass"),
                            Tab::new("calm", "Calm Content"),
                            Tab::new("optics", "Optics Notes"),
                        ],
                        sel,
                    ))
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(520.0),
        height: px(120.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;
    window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        16,
    )))?;
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    // Advance across selection transition and settle; mirror highlight should never inject accent blue.
    for step in 2..=36 {
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        let accent_blue_glyph_px = (20..=72)
            .flat_map(|y| (20..=440).map(move |x| (x, y)))
            .filter(|&(x, y)| {
                let p = buf[y * 520 + x];
                p[2] > 210 && p[0] < 40 && p[1] < 170 && i32::from(p[2]) - i32::from(p[0]) > 170
            })
            .count();
        assert!(
            accent_blue_glyph_px < 12,
            "tabs sliding lens highlight at step {step} should not stamp vivid blue accent glyphs over neutral text (count={accent_blue_glyph_px})"
        );
        window.frame_submitted()?;
    }

    Ok(())
}

#[test]
fn resting_pill_indicators_stay_translucent_glass_without_inset_rim() -> Result<()> {
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = LiquidGlassTheme::new(mode);
        let seg_max_alpha = if mode.is_dark() { 80 } else { 225 };
        let nav_max_alpha = 80;

        let tabs = theme.tabs_style(TabsSpec {
            variant: None,
            size: ControlSize::Md,
        });
        assert!(
            matches!(tabs.indicator_bg, Fill::Solid(c) if c.alpha <= seg_max_alpha && c.alpha > 0)
        );
        assert!(!tabs.indicator_shadows.iter().any(|s| s.inset));

        let seg = theme.segmented_style(
            SegmentedSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            false,
        );
        assert!(
            matches!(seg.indicator_bg, Fill::Solid(c) if c.alpha <= seg_max_alpha && c.alpha > 0)
        );
        assert!(!seg.indicator_shadows.iter().any(|s| s.inset));

        let nav = theme.navigation_bar_style();
        assert!(
            matches!(nav.indicator_bg, Fill::Solid(c) if c.alpha <= nav_max_alpha && c.alpha > 0)
        );
        assert!(!nav.indicator_shadows.iter().any(|s| s.inset));
        let nav_bd = nav.backdrop.as_ref().expect("nav outer glass backdrop");
        assert_eq!(
            nav_bd.shader,
            solor_effects::LiquidGlass::regular()
                .frost(0.50)
                .into_shader(),
            "{mode:?} NavigationBar outer glass must use medium frost shader tier"
        );
        let packed_tint_a = ((nav_bd.params[1].max(0.0) as u32) >> 18) & 63;
        assert!(
            packed_tint_a <= 11,
            "{mode:?} NavigationBar outer glass tint must stay translucent (packed_tint_a={packed_tint_a})"
        );
    }

    // Render NavigationBar with two items over split vibrant backdrops (left pink, right sky-blue).
    // Even at rest, the selected left pill must show noticeable pink chroma (not near-white plastic).
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let nav_idx = cx.signal(0_usize);
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .child(
                        div()
                            .absolute()
                            .left(px(0.0))
                            .top(px(0.0))
                            .w(px(200.0))
                            .h(px(120.0))
                            .bg(rgb(0xf472b6)),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(200.0))
                            .top(px(0.0))
                            .w(px(200.0))
                            .h(px(120.0))
                            .bg(rgb(0x38bdf8)),
                    )
                    .child(
                        div()
                            .w_full()
                            .h_full()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .child(
                                NavigationBar::new(
                                    nav_idx,
                                    [
                                        NavigationBarItem::new(0_usize, "One"),
                                        NavigationBarItem::new(1_usize, "Two"),
                                    ],
                                )
                                .safe_area(false)
                                .w(px(320.0)),
                            ),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(400.0),
        height: px(120.0),
    };
    // Sample left edge interior inside selected pill (x=64, y=60) and right edge interior inside
    // outer bar glass (x=336, y=60): both must stay highly translucent rather than milky white.
    let (pill_sample, outer_sample) = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        (buf[60 * 400 + 64], buf[60 * 400 + 336])
    };
    window.frame_submitted()?;
    let r_minus_g = i32::from(pill_sample[0]) - i32::from(pill_sample[1]);
    let r_minus_b = i32::from(pill_sample[0]) - i32::from(pill_sample[2]);
    assert!(
        r_minus_g >= 40 && r_minus_b >= 18,
        "resting glass pill over vibrant pink backdrop should remain translucent (sample={pill_sample:?}, R-G={r_minus_g}, R-B={r_minus_b})"
    );
    let b_minus_r = i32::from(outer_sample[2]) - i32::from(outer_sample[0]);
    assert!(
        outer_sample[0] <= 110 && b_minus_r >= 135,
        "outer navigation bar glass over sky-blue backdrop should stay translucent rather than milky opaque (sample={outer_sample:?}, B-R={b_minus_r})"
    );
    Ok(())
}

#[test]
fn navigation_bar_release_settle_has_no_flash_spike() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = LiquidGlassTheme::new(mode);
        let tabs_lens = theme
            .tabs_style(TabsSpec {
                variant: None,
                size: ControlSize::Md,
            })
            .indicator_lens_backdrop
            .unwrap();
        let seg_lens = theme
            .segmented_style(
                SegmentedSpec {
                    variant: None,
                    size: ControlSize::Md,
                    full_width: false,
                },
                false,
            )
            .indicator_lens_backdrop
            .unwrap();
        let nav_lens = theme
            .navigation_bar_style()
            .indicator_lens_backdrop
            .unwrap();
        for (name, bd) in [
            ("tabs", &tabs_lens),
            ("segmented", &seg_lens),
            ("nav", &nav_lens),
        ] {
            let glow_bits = (bd.params[3].max(0.0) as u32) & 63;
            assert_eq!(
                glow_bits, 0,
                "{name} indicator_lens_backdrop must not bake initial press_glow"
            );
        }
    }

    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let nav_idx = cx.signal(0_usize);
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xd8e0ec))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .child(
                        NavigationBar::new(
                            nav_idx,
                            [
                                NavigationBarItem::new(0_usize, "One"),
                                NavigationBarItem::new(1_usize, "Two"),
                            ],
                        )
                        .safe_area(false)
                        .w(px(320.0)),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(400.0),
        height: px(120.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    // Tap/release right half ("Two", centered around x=280, y=60) and track blue-accent glyph
    // pixels + average luma inside the target pill box across slide and settle frames.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(280.0, 60.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(280.0, 60.0),
        PointerButton::Primary,
    )))?;

    let mut blue_counts = Vec::with_capacity(40);
    let mut avg_lumas = Vec::with_capacity(40);
    for step in 1..=40 {
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let (blue_px, avg_luma) = {
            let frame = window.frame(size, RasterScale::ONE)?;
            let buf = frame.rgba.as_chunks::<4>().0;
            let mut count = 0_usize;
            let mut luma_sum = 0.0_f64;
            let mut n = 0_usize;
            for y in 36..84 {
                for x in 204..352 {
                    let p = buf[y * 400 + x];
                    if p[2] > 180 && i32::from(p[2]) - i32::from(p[0]) > 100 {
                        count += 1;
                    }
                    luma_sum += 0.2126 * f64::from(p[0])
                        + 0.7152 * f64::from(p[1])
                        + 0.0722 * f64::from(p[2]);
                    n += 1;
                }
            }
            (count, luma_sum / (n as f64))
        };
        window.frame_submitted()?;
        blue_counts.push(blue_px);
        avg_lumas.push(avg_luma);
    }

    // Once settled onto "Two" (second half of frames), accent glyph pixels remain continuously
    // lit (no grey dip at mirror_row unmount) and average luma has no sudden frame-to-frame spike.
    let tail_blues = &blue_counts[20..];
    assert!(
        tail_blues.iter().all(|&c| c >= 20),
        "selected label pixels must not flash grey at settle boundary: counts={blue_counts:?}"
    );
    let max_luma_jump = avg_lumas[20..]
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0_f64, f64::max);
    assert!(
        max_luma_jump < 2.5,
        "settling tail must not flash brightness between frames (max_luma_jump={max_luma_jump:.2}, lumas={avg_lumas:.1?})"
    );
    Ok(())
}

#[test]
fn navigation_bar_press_hold_blooms_immediately_on_selected_and_unselected_tabs() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(7),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let bg = [0xd8_u8, 0xe0, 0xec, 0xff];
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let nav_idx = cx.signal(0_usize);
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xd8e0ec))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .child(
                        NavigationBar::new(
                            nav_idx,
                            [
                                NavigationBarItem::new(0_usize, "Showcase"),
                                NavigationBarItem::new(1_usize, "Controls"),
                            ],
                        )
                        .safe_area(false)
                        .w(px(320.0)),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(400.0),
        height: px(120.0),
    };
    let rest_overhang_diff = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        // Resting 60px bar sits at y = 30..90; y = 26 is 4px above the resting bar.
        (80..160)
            .filter(|&x| {
                let p = buf[26 * 400 + x];
                p[0].abs_diff(bg[0]) > 4 || p[1].abs_diff(bg[1]) > 4 || p[2].abs_diff(bg[2]) > 4
            })
            .count()
    };
    window.frame_submitted()?;
    assert_eq!(
        rest_overhang_diff, 0,
        "resting NavigationBar should not overhang at y = 26"
    );

    // 1. Press and hold in place on ALREADY-SELECTED tab 0 (x = 120, y = 60) with NO drag or release.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(120.0, 60.0),
        PointerButton::Primary,
    )))?;
    let mut t_ms = 0_u64;
    for _ in 0..9 {
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    t_ms += 16;
    window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        t_ms,
    )))?;
    let sel_hold_overhang = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        (80..160)
            .filter(|&x| {
                let p = buf[26 * 400 + x];
                p[0].abs_diff(bg[0]) > 4 || p[1].abs_diff(bg[1]) > 4 || p[2].abs_diff(bg[2]) > 4
            })
            .count()
    };
    window.frame_submitted()?;
    assert!(
        sel_hold_overhang > 20,
        "pressing selected tab in place must bloom overhanging clear droplet (got {sel_hold_overhang} overhanging px)"
    );

    // Release tab 0 and let it settle.
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(120.0, 60.0),
        PointerButton::Primary,
    )))?;
    for _ in 0..35 {
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }

    let settled_before_unsel = window.frame(size, RasterScale::ONE)?.rgba.to_vec();
    window.frame_submitted()?;

    // 2. Press and hold in place on UNSELECTED tab 1 (x = 280, y = 60) with NO drag or release:
    // must activate lens immediately by 48ms (no 100ms hold freeze) and overhang tab 1 once open.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(280.0, 60.0),
        PointerButton::Primary,
    )))?;
    for _ in 0..2 {
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    t_ms += 16;
    window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        t_ms,
    )))?;
    let changed_at_48ms = {
        let frame = window.frame(size, RasterScale::ONE)?;
        frame
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(settled_before_unsel.as_chunks::<4>().0.iter())
            .filter(|(a, b)| {
                a[0].abs_diff(b[0]) > 3 || a[1].abs_diff(b[1]) > 3 || a[2].abs_diff(b[2]) > 3
            })
            .count()
    };
    window.frame_submitted()?;
    assert!(
        changed_at_48ms > 200,
        "pressing unselected tab must begin sliding & blooming lens by 48ms without 100ms freeze (changed_px={changed_at_48ms})"
    );

    for _ in 0..8 {
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    t_ms += 16;
    window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        t_ms,
    )))?;
    let (unsel_hold_overhang, tab0_blue, tab1_blue) = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        let overhang = (240..320)
            .filter(|&x| {
                let p = buf[26 * 400 + x];
                p[0].abs_diff(bg[0]) > 4 || p[1].abs_diff(bg[1]) > 4 || p[2].abs_diff(bg[2]) > 4
            })
            .count();
        let mut b0 = 0_usize;
        let mut b1 = 0_usize;
        for y in 36..84 {
            for x in 50..190 {
                let p = buf[y * 400 + x];
                if p[2] > 180 && i32::from(p[2]) - i32::from(p[0]) > 100 {
                    b0 += 1;
                }
            }
            for x in 210..350 {
                let p = buf[y * 400 + x];
                if p[2] > 180 && i32::from(p[2]) - i32::from(p[0]) > 100 {
                    b1 += 1;
                }
            }
        }
        (overhang, b0, b1)
    };
    window.frame_submitted()?;
    assert!(
        unsel_hold_overhang > 20,
        "holding unselected tab in place must bloom overhanging clear droplet over tab 1 (got {unsel_hold_overhang})"
    );
    assert_eq!(
        tab0_blue, 0,
        "previously selected tab must drop active blue highlight while pressing unselected tab"
    );
    assert!(
        tab1_blue >= 20,
        "pressed unselected tab must display active blue highlight inside the lens (got {tab1_blue})"
    );
    Ok(())
}

#[test]
fn navigation_bar_fast_drag_stretches_and_squashes_droplet_then_rebounds() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(9),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let bg = [0xd8_u8, 0xe0, 0xec, 0xff];
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let nav_idx = cx.signal(0_usize);
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xd8e0ec))
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .child(
                        NavigationBar::new(
                            nav_idx,
                            [
                                NavigationBarItem::new(0_usize, "Showcase"),
                                NavigationBarItem::new(1_usize, "Controls"),
                                NavigationBarItem::new(2_usize, "Overlays"),
                                NavigationBarItem::new(3_usize, "Hierarchy"),
                            ],
                        )
                        .safe_area(false)
                        .w(px(360.0)),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(420.0),
        height: px(120.0),
    };
    let _ = window.frame(size, RasterScale::ONE)?;
    window.frame_submitted()?;

    // 1. Hold in place on Tab 0 (x = 75, y = 60) until stationary bloom settles.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(75.0, 60.0),
        PointerButton::Primary,
    )))?;
    let mut t_ms = 0_u64;
    for _ in 0..14 {
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    t_ms += 16;
    window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        t_ms,
    )))?;
    let stationary_top_overhang = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        (30..390)
            .filter(|&x| {
                let p = buf[26 * 420 + x];
                p[0].abs_diff(bg[0]) > 4 || p[1].abs_diff(bg[1]) > 4 || p[2].abs_diff(bg[2]) > 4
            })
            .count()
    };
    window.frame_submitted()?;
    assert!(
        stationary_top_overhang > 25,
        "stationary bloom should overhang above y = 26 (got {stationary_top_overhang})"
    );

    // 2. Whip rapidly right across all 4 tabs (x = 75 -> 195 -> 325 -> 405 past right end-cap!).
    for target_x in [195.0, 325.0, 405.0] {
        window.event(WindowEvent::Pointer(PointerInput::Move(sample(
            target_x, 60.0,
        ))))?;
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    t_ms += 16;
    window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        t_ms,
    )))?;
    let fast_top_overhang = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        (30..390)
            .filter(|&x| {
                let p = buf[26 * 420 + x];
                p[0].abs_diff(bg[0]) > 4 || p[1].abs_diff(bg[1]) > 4 || p[2].abs_diff(bg[2]) > 4
            })
            .count()
    };
    window.frame_submitted()?;
    assert!(
        fast_top_overhang < stationary_top_overhang / 2,
        "high-speed droplet must squash vertically in mid-flight (fast_top={fast_top_overhang} vs stationary={stationary_top_overhang})"
    );

    // 3. Continue holding at x = 405 past right end-cap for 6 frames so droplet reaches end-cap.
    for _ in 0..6 {
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    t_ms += 16;
    window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
        t_ms,
    )))?;
    let max_overhang_x = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        (391..420)
            .filter(|&x| {
                let p = buf[60 * 420 + x];
                p[0].abs_diff(bg[0]) > 4 || p[1].abs_diff(bg[1]) > 4 || p[2].abs_diff(bg[2]) > 4
            })
            .max()
            .unwrap_or(0)
    };
    window.frame_submitted()?;
    assert!(
        max_overhang_x >= 400,
        "rubber-banded drag past right end-cap (x = 390) must overhang past x = 400 (max_x={max_overhang_x})"
    );

    // 4. Release and verify clean settle back to resting bounds (zero overhang).
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(405.0, 60.0),
        PointerButton::Primary,
    )))?;
    for _ in 0..40 {
        t_ms += 16;
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            t_ms,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    let settled_overhang = {
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        (30..390)
            .filter(|&x| {
                let p = buf[26 * 420 + x];
                p[0].abs_diff(bg[0]) > 4 || p[1].abs_diff(bg[1]) > 4 || p[2].abs_diff(bg[2]) > 4
            })
            .count()
    };
    window.frame_submitted()?;
    assert_eq!(
        settled_overhang, 0,
        "droplet must settle back inside resting bar after rebound"
    );
    Ok(())
}

#[test]
fn row3_glass_cap_checkbox_radio_button_group_and_disclosure_remain_interactive() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut ui = Ui::with_font(font.to_vec())?;
    let checked = ui.context().signal(false);
    let radio_val = ui.context().signal(SharedString::from("a"));
    let group_val = ui.context().signal(SharedString::from("first"));
    let disc_open = ui.context().signal(false);
    let search_state = ui.context().signal(TextInputState::new(""));
    let input_state = ui.context().signal(TextInputState::new("Glass"));

    let checked_flag = std::rc::Rc::new(std::cell::Cell::new(false));
    let checked_cb = std::rc::Rc::clone(&checked_flag);
    let radio_log = std::rc::Rc::new(std::cell::RefCell::new(SharedString::from("a")));
    let radio_cb = std::rc::Rc::clone(&radio_log);
    let group_log = std::rc::Rc::new(std::cell::RefCell::new(SharedString::from("first")));
    let group_cb = std::rc::Rc::clone(&group_log);
    let disc_flag = std::rc::Rc::new(std::cell::Cell::new(false));
    let disc_cb = std::rc::Rc::clone(&disc_flag);

    let mut window = CpuWindow::mount_with_background(
        ui,
        component(move |cx| {
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            let checked_cb = std::rc::Rc::clone(&checked_cb);
            let radio_cb = std::rc::Rc::clone(&radio_cb);
            let group_cb = std::rc::Rc::clone(&group_cb);
            let disc_cb = std::rc::Rc::clone(&disc_cb);
            provide_widget_theme(
                runtime,
                div()
                    .relative()
                    .w_full()
                    .h_full()
                    .bg(rgb(0xc8dcf8))
                    .child(
                        div().absolute().left(px(20.0)).top(px(20.0)).child(
                            Checkbox::new(checked)
                                .label("Glass Cap")
                                .w(px(200.0))
                                .h(px(30.0))
                                .on_change(move |next, _| {
                                    checked_cb.set(next);
                                    Ok(())
                                }),
                        ),
                    )
                    .child(
                        div().absolute().left(px(20.0)).top(px(60.0)).child(
                            RadioGroup::new(
                                [RadioOption::new("a", "One"), RadioOption::new("b", "Two")],
                                radio_val,
                            )
                            .on_change(move |next, _| {
                                *radio_cb.borrow_mut() = next;
                                Ok(())
                            }),
                        ),
                    )
                    .child(
                        div().absolute().left(px(20.0)).top(px(136.0)).child(
                            ButtonGroup::new(
                                group_val,
                                [
                                    ButtonGroupItem::new(SharedString::from("first"), "A"),
                                    ButtonGroupItem::new(SharedString::from("second"), "B"),
                                ],
                            )
                            .on_change(move |next, _| {
                                *group_cb.borrow_mut() = next.clone();
                                Ok(())
                            }),
                        ),
                    )
                    .child(
                        div().absolute().left(px(20.0)).top(px(192.0)).child(
                            Disclosure::new("Details", div().h(px(20.0)).w(px(120.0)))
                                .open(disc_open)
                                .w(px(260.0))
                                .on_open_change(move |open, _| {
                                    disc_cb.set(open);
                                    Ok(())
                                }),
                        ),
                    )
                    .child(
                        div().absolute().left(px(20.0)).top(px(270.0)).child(
                            Accordion::new([AccordionItem::new(
                                "tile",
                                "Tile",
                                div().h(px(16.0)).w(px(100.0)),
                            )])
                            .w(px(260.0)),
                        ),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(20.0))
                            .top(px(330.0))
                            .child(SearchBar::new(search_state).w(px(260.0))),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(20.0))
                            .top(px(380.0))
                            .child(TextInput::new(input_state).w(px(200.0))),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(240.0))
                            .top(px(388.0))
                            .child(Badge::new(BadgeContent::Count(7)).variant("primary")),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(420.0),
        height: px(440.0),
    };
    let initial_bytes = {
        let frame = window.frame(size, RasterScale::ONE)?;
        assert_eq!(
            frame.size,
            DeviceSize {
                width: 420,
                height: 440,
            }
        );
        frame.rgba.to_vec()
    };
    window.frame_submitted()?;

    // Click Checkbox overhanging glass cap near (31, 35)
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(31.0, 35.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(31.0, 35.0),
        PointerButton::Primary,
    )))?;
    assert!(
        checked_flag.get(),
        "checkbox click through overhanging glass cap should toggle checked state"
    );

    // Click second RadioGroup option overhanging glass cap near (31, 109)
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(31.0, 109.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(31.0, 109.0),
        PointerButton::Primary,
    )))?;
    assert_eq!(
        radio_log.borrow().as_ref(),
        "b",
        "radio click through overhanging glass cap should update selection"
    );

    // Click second ButtonGroup item ("B") near (84, 156)
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(84.0, 156.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(84.0, 156.0),
        PointerButton::Primary,
    )))?;
    assert_eq!(
        group_log.borrow().as_ref(),
        "second",
        "button group click should update selection"
    );

    // Click Disclosure header near (80, 212)
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(80.0, 212.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Up(
        sample(80.0, 212.0),
        PointerButton::Primary,
    )))?;
    assert!(disc_flag.get(), "disclosure click should open panel");

    // Step frames so glass cap press swell and group jelly springs animate cleanly.
    for step in 1..=6 {
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }

    let after_bytes = {
        let frame = window.frame(size, RasterScale::ONE)?;
        frame.rgba.to_vec()
    };
    window.frame_submitted()?;
    assert_ne!(
        initial_bytes, after_bytes,
        "interactive toggles should visibly update the offscreen frame"
    );
    Ok(())
}

#[test]
fn open_glass_disclosure_flattens_trigger_bottom_corners_on_hover() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let font = include_bytes!("../../../fixtures/fonts/NotoSansCJKsc-fixture.otf");
    let mut window = CpuWindow::mount_with_background(
        Ui::with_font(font.to_vec())?,
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::dark());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(0x101824))
                    .child(
                        Disclosure::new("Header", div().h(px(32.0)).w(px(120.0)))
                            .default_open(true)
                            .w(px(220.0)),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(220.0),
        height: px(96.0),
    };
    let idle_bl = {
        let frame = window.frame(size, RasterScale::ONE)?;
        frame.rgba.as_chunks::<4>().0[37 * 220 + 2]
    };
    window.frame_submitted()?;

    window.event(WindowEvent::Pointer(PointerInput::Move(sample(
        110.0, 20.0,
    ))))?;
    for step in 1..=14 {
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let _ = window.frame(size, RasterScale::ONE)?;
        window.frame_submitted()?;
    }
    let hover_bl = {
        let frame = window.frame(size, RasterScale::ONE)?;
        frame.rgba.as_chunks::<4>().0[37 * 220 + 2]
    };
    window.frame_submitted()?;

    let luma =
        |p: [u8; 4]| 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
    assert!(
        luma(hover_bl) > luma(idle_bl) + 1.0,
        "hover highlight on open disclosure header must reach bottom-left corner without rounded cutout: idle={idle_bl:?} hover={hover_bl:?}"
    );
    Ok(())
}

#[test]
fn liquid_glass_theme_applies_ios_specular_rim_hierarchy() {
    let assert_static_rim = |name: &str, backdrop: &solor_widgets::SurfaceBackdrop| {
        let packed_rim = ((backdrop.params[2].max(0.0) as u32) >> 4) & 31;
        assert!(packed_rim > 0, "{name} should carry studio rim_light > 0");
        assert!(
            backdrop.cursor_light_params.is_none(),
            "{name} should stay static without cursor_light_params repaint churn"
        );
    };
    let assert_interactive_rim = |name: &str, backdrop: &solor_widgets::SurfaceBackdrop| {
        let packed_rim = ((backdrop.params[2].max(0.0) as u32) >> 4) & 31;
        assert!(
            packed_rim > 0,
            "{name} should carry interactive rim_light > 0"
        );
        assert!(
            backdrop.cursor_light_params.is_some(),
            "{name} should attach cursor_light_params"
        );
    };

    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = LiquidGlassTheme::new(mode);

        // Single-line inputs (regular & SearchBar): idle stays calm without rim glare;
        // focus restores glass rim highlight without a blue outer focus ring.
        for variant in [None, Some("search_bar")] {
            let idle_input = theme.input_style(
                InputSpec {
                    variant,
                    size: ControlSize::Md,
                    multiline: false,
                    full_width: false,
                },
                InputState::default(),
            );
            assert_eq!(idle_input.focus_ring, FocusRingStyle::NONE);
            assert_eq!(idle_input.border_width, px(1.0));
            let idle_bd = idle_input.backdrop.as_ref().expect("idle input backdrop");
            assert_eq!(
                ((idle_bd.params[2].max(0.0) as u32) >> 4) & 31,
                0,
                "idle input should suppress rim highlight"
            );
            assert!(idle_bd.cursor_light_params.is_none());

            let focused_input = theme.input_style(
                InputSpec {
                    variant,
                    size: ControlSize::Md,
                    multiline: false,
                    full_width: false,
                },
                InputState {
                    focused: true,
                    focus_visible: true,
                    ..InputState::default()
                },
            );
            assert_eq!(focused_input.focus_ring, FocusRingStyle::NONE);
            assert_eq!(focused_input.border_width, px(1.0));
            assert_static_rim(
                "focused input",
                focused_input
                    .backdrop
                    .as_ref()
                    .expect("focus input backdrop"),
            );
        }

        // Glass buttons across variants and interactive states carry pointer-reactive rim light.
        for variant in [None, Some("primary"), Some("clear"), Some("destructive")] {
            for state in [
                ButtonState::default(),
                ButtonState {
                    hovered: true,
                    ..ButtonState::default()
                },
                ButtonState {
                    focused: true,
                    ..ButtonState::default()
                },
                ButtonState {
                    pressed: true,
                    ..ButtonState::default()
                },
            ] {
                let btn = theme.button_style(
                    ButtonSpec {
                        variant,
                        size: ControlSize::Md,
                        full_width: false,
                        default_action: false,
                        has_label: true,
                        has_icon: false,
                    },
                    state,
                );
                assert_eq!(btn.focus_ring, FocusRingStyle::NONE);
                assert_interactive_rim("button", btn.backdrop.as_ref().expect("button backdrop"));
            }
        }

        // Large container cards, tracks, and floating overlays carry static studio rim light.
        let card = theme.card_style(
            CardSpec {
                variant: Some("elevated"),
                interactive: false,
            },
            CardState::default(),
        );
        assert_static_rim("card", card.backdrop.as_ref().expect("card backdrop"));
        assert_static_rim(
            "floating toolbar",
            theme
                .floating_toolbar_style()
                .backdrop
                .as_ref()
                .expect("floating toolbar backdrop"),
        );
        assert_static_rim(
            "app bar",
            theme
                .app_bar_style(
                    AppBarSpec { variant: None },
                    AppBarState { scrolled: false },
                )
                .backdrop
                .as_ref()
                .expect("app bar backdrop"),
        );
        let nav = theme.navigation_bar_style();
        assert_static_rim(
            "navigation bar track",
            nav.backdrop.as_ref().expect("nav track backdrop"),
        );
        assert_interactive_rim(
            "navigation bar lens",
            nav.indicator_lens_backdrop
                .as_ref()
                .expect("nav lens backdrop"),
        );
        let radius_bits = |bd: &solor_widgets::SurfaceBackdrop| -> u32 {
            ((bd.params[1].max(0.0) as u32) >> 11) & 127
        };
        assert_eq!(
            radius_bits(nav.indicator_lens_backdrop.as_ref().unwrap()),
            126
        );
        let tabs = theme.tabs_style(TabsSpec {
            variant: None,
            size: ControlSize::Md,
        });
        assert_static_rim(
            "tabs track",
            tabs.list_backdrop.as_ref().expect("tabs track backdrop"),
        );
        let tabs_lens = tabs
            .indicator_lens_backdrop
            .as_ref()
            .expect("tabs lens backdrop");
        assert_interactive_rim("tabs lens", tabs_lens);
        assert_eq!(radius_bits(tabs_lens), 127);
        let seg = theme.segmented_style(
            SegmentedSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            false,
        );
        assert_static_rim(
            "segmented track",
            seg.backdrop.as_ref().expect("segmented track backdrop"),
        );
        let seg_lens = seg
            .indicator_lens_backdrop
            .as_ref()
            .expect("segmented lens backdrop");
        assert_interactive_rim("segmented lens", seg_lens);
        assert_eq!(radius_bits(seg_lens), 126);
        assert!(seg_lens.droplet_overlay.is_some());
        assert_static_rim(
            "popover",
            theme
                .popover_style(PopoverSpec {
                    variant: None,
                    size: ControlSize::Md,
                })
                .backdrop
                .as_ref()
                .expect("popover backdrop"),
        );
        assert_static_rim(
            "menu",
            theme
                .menu_style(MenuSpec {
                    variant: None,
                    size: ControlSize::Md,
                })
                .backdrop
                .as_ref()
                .expect("menu backdrop"),
        );
        let select_spec = SelectSpec {
            variant: None,
            size: ControlSize::Md,
            full_width: false,
        };
        assert_static_rim(
            "select popup",
            theme
                .select_popup_style(select_spec)
                .backdrop
                .as_ref()
                .expect("select popup backdrop"),
        );
        for trigger_state in [
            SelectTriggerState::default(),
            SelectTriggerState {
                hovered: true,
                focused: true,
                open: true,
                ..SelectTriggerState::default()
            },
        ] {
            assert_interactive_rim(
                "select trigger",
                theme
                    .select_trigger_style(select_spec, trigger_state)
                    .backdrop
                    .as_ref()
                    .expect("select trigger backdrop"),
            );
        }
        assert_static_rim(
            "dialog",
            theme
                .dialog_style(DialogSpec {
                    variant: None,
                    size: ControlSize::Md,
                })
                .surface_backdrop
                .as_ref()
                .expect("dialog backdrop"),
        );
        assert_static_rim(
            "toast",
            theme
                .toast_style(ToastSpec {
                    variant: None,
                    kind: ToastKind::Info,
                    size: ControlSize::Md,
                })
                .backdrop
                .as_ref()
                .expect("toast backdrop"),
        );
        assert_static_rim(
            "tooltip",
            theme
                .tooltip_style(TooltipSpec { variant: None })
                .backdrop
                .as_ref()
                .expect("tooltip backdrop"),
        );
        assert_static_rim(
            "disclosure",
            theme
                .disclosure_style(
                    DisclosureSpec {
                        variant: None,
                        size: ControlSize::Md,
                    },
                    DisclosureState::default(),
                )
                .root_backdrop
                .as_ref()
                .expect("disclosure backdrop"),
        );
        assert_static_rim(
            "accordion item",
            theme
                .accordion_item_style(
                    AccordionSpec {
                        variant: Some("card"),
                        size: ControlSize::Md,
                    },
                    DisclosureState::default(),
                )
                .item_backdrop
                .as_ref()
                .expect("accordion item backdrop"),
        );
        assert_interactive_rim(
            "button group chrome",
            theme
                .button_group_chrome()
                .backdrop
                .as_ref()
                .expect("button group backdrop"),
        );
        for variant in [Some("neutral"), Some("primary")] {
            assert_static_rim(
                "badge",
                theme
                    .badge_style(BadgeSpec {
                        variant,
                        size: ControlSize::Md,
                    })
                    .backdrop
                    .as_ref()
                    .expect("badge backdrop"),
            );
        }
        assert_interactive_rim(
            "checkbox cap",
            theme
                .checkbox_style(
                    CheckboxSpec {
                        variant: None,
                        size: ControlSize::Md,
                    },
                    CheckboxState::default(),
                )
                .cap_backdrop
                .as_ref()
                .expect("checkbox cap backdrop"),
        );
        assert_interactive_rim(
            "radio cap",
            theme
                .radio_style(
                    RadioSpec {
                        variant: None,
                        size: ControlSize::Md,
                    },
                    RadioState::default(),
                )
                .cap_backdrop
                .as_ref()
                .expect("radio cap backdrop"),
        );
        assert_interactive_rim(
            "switch lens",
            theme
                .switch_style(
                    SwitchSpec {
                        variant: None,
                        size: ControlSize::Md,
                    },
                    SwitchState::default(),
                )
                .thumb_lens_backdrop
                .as_ref()
                .expect("switch lens backdrop"),
        );
        assert_interactive_rim(
            "slider lens",
            theme
                .slider_style(
                    SliderSpec {
                        variant: None,
                        size: ControlSize::Md,
                        wavy: false,
                    },
                    SliderState::default(),
                )
                .thumb_lens_backdrop
                .as_ref()
                .expect("slider lens backdrop"),
        );
        for variant in [None, Some("primary")] {
            let action = theme.action_button_style(
                ActionButtonSpec {
                    variant,
                    size: ControlSize::Md,
                },
                ActionButtonState {
                    hovered: true,
                    ..ActionButtonState::default()
                },
            );
            assert_interactive_rim(
                "action button pill",
                action.pill_backdrop.as_ref().expect("action pill backdrop"),
            );
            assert_interactive_rim(
                "action button droplet",
                action
                    .droplet_backdrop
                    .as_ref()
                    .expect("action droplet backdrop"),
            );
            assert_interactive_rim(
                "action button merged",
                action
                    .merged_backdrop
                    .as_ref()
                    .expect("action merged backdrop"),
            );
        }
        for variant in [None, Some("neutral")] {
            let slide = theme.slide_to_confirm_style(
                SlideToConfirmSpec {
                    variant,
                    size: ControlSize::Md,
                },
                SlideToConfirmState {
                    hovered: true,
                    ..SlideToConfirmState::default()
                },
            );
            assert_interactive_rim(
                "slide resting",
                slide
                    .thumb_resting_backdrop
                    .as_ref()
                    .expect("slide resting backdrop"),
            );
            assert_interactive_rim(
                "slide lens",
                slide
                    .thumb_lens_backdrop
                    .as_ref()
                    .expect("slide lens backdrop"),
            );
            assert_interactive_rim(
                "slide success",
                slide
                    .thumb_success_backdrop
                    .as_ref()
                    .expect("slide success backdrop"),
            );
        }
        assert_static_rim(
            "date reel",
            theme
                .date_reel_style(DateReelSpec { variant: None })
                .backdrop
                .as_ref()
                .expect("date reel backdrop"),
        );
    }
}

#[test]
fn segmented_outer_glass_track_stays_static_while_inner_thumb_swells() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    let bg = [0x14, 0x18, 0x24, 0xff];
    let mut window = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let sel = cx.signal(SharedString::from("day"));
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::dark());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .bg(rgb(0x141824))
                    .child(
                        div().absolute().left(px(40.0)).top(px(40.0)).child(
                            Segmented::new(
                                [
                                    Segment::new("day", "Day"),
                                    Segment::new("week", "Week"),
                                    Segment::new("month", "Month"),
                                    Segment::new("year", "Year"),
                                ],
                                sel,
                            )
                            .w(px(320.0)),
                        ),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;

    let size = solor::layout::Size {
        width: px(400.0),
        height: px(120.0),
    };
    let rest_frame = window.frame(size, RasterScale::ONE)?;
    let rest_px = rest_frame.rgba.as_chunks::<4>().0.to_vec();
    window.frame_submitted()?;

    // Track spans x=40..360, y=40..78. Capture the exact resting pixel 1px outside the right end-cap.
    let far_right_before = rest_px[59 * 400 + 362];

    // Press slot 0 ("Day") and drag right toward slot 1 ("Week") so the inner glass thumb swells.
    window.event(WindowEvent::Pointer(PointerInput::Down(
        sample(80.0, 59.0),
        PointerButton::Primary,
    )))?;
    window.event(WindowEvent::Pointer(PointerInput::Move(sample(
        130.0, 59.0,
    ))))?;

    let mut saw_thumb_overhang_above = false;
    for step in 1..=10 {
        window.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let frame = window.frame(size, RasterScale::ONE)?;
        let buf = frame.rgba.as_chunks::<4>().0;
        // Far-right pixel just outside the track must remain unchanged (outer track does not swell).
        let far_right_now = buf[59 * 400 + 362];
        assert_eq!(
            far_right_now, far_right_before,
            "outer glass track must stay static at step {step}: before={far_right_before:?}, now={far_right_now:?}"
        );
        // Pixels just above the track over the sliding thumb (y=37..39, x=60..190) show the swollen thumb.
        if (37..=39).any(|y| (60..=190).any(|x| buf[y * 400 + x] != rest_px[y * 400 + x])) {
            saw_thumb_overhang_above = true;
        }
        window.frame_submitted()?;
    }

    assert!(
        saw_thumb_overhang_above && bg != rest_px[59 * 400 + 200],
        "inner glass thumb should swell above the static outer glass track during drag"
    );
    Ok(())
}

#[test]
fn glass_foreground_colors_meet_wcag_aa_contrast_in_light_and_dark_modes() {
    fn channel_linear(c: u8) -> f64 {
        let s = f64::from(c) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    }
    fn rel_luma(c: solor::Rgba) -> f64 {
        0.2126 * channel_linear(c.red)
            + 0.7152 * channel_linear(c.green)
            + 0.0722 * channel_linear(c.blue)
    }
    fn contrast(fg: solor::Rgba, bg: solor::Rgba) -> f64 {
        let (a, b) = (rel_luma(fg), rel_luma(bg));
        let (hi, lo) = if a >= b { (a, b) } else { (b, a) };
        (hi + 0.05) / (lo + 0.05)
    }
    fn over(src: solor::Rgba, dst: solor::Rgba) -> solor::Rgba {
        let a = f32::from(src.alpha) / 255.0;
        let mix = |s: u8, d: u8| -> u8 {
            (f32::from(s) * a + f32::from(d) * (1.0 - a))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        solor::Rgba::new(
            mix(src.red, dst.red),
            mix(src.green, dst.green),
            mix(src.blue, dst.blue),
            255,
        )
    }
    fn tint_from_backdrop(bd: &solor_widgets::SurfaceBackdrop) -> solor::Rgba {
        let p0 = bd.params[0].max(0.0) as u32;
        let p1 = bd.params[1].max(0.0) as u32;
        let alpha_6 = (p1 >> 18) & 63;
        solor::Rgba::new(
            ((p0 >> 16) & 255) as u8,
            ((p0 >> 8) & 255) as u8,
            (p0 & 255) as u8,
            ((alpha_6 * 255 + 31) / 63).min(255) as u8,
        )
    }
    fn solid_color(fill: &Fill) -> solor::Rgba {
        match fill {
            Fill::Solid(c) => *c,
            other => panic!("expected solid fill, got {other:?}"),
        }
    }

    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        let theme = LiquidGlassTheme::new(mode);
        let canvas = theme.palette().canvas;

        // ButtonGroup selected & unselected over canvas + pill glass tint (+ selected fill).
        let group_tint = tint_from_backdrop(theme.button_group_chrome().backdrop.as_ref().unwrap());
        let group_bg = over(group_tint, canvas);
        let group_sel = theme.button_group_item_style(
            ButtonGroupSpec {
                variant: None,
                size: ControlSize::Md,
                connected_group: true,
                slot: ButtonGroupSlot::Last,
            },
            ButtonGroupState {
                selected: true,
                ..ButtonGroupState::default()
            },
        );
        let group_sel_bg = over(solid_color(&group_sel.bg), group_bg);
        let group_idle = theme.button_group_item_style(
            ButtonGroupSpec {
                variant: None,
                size: ControlSize::Md,
                connected_group: true,
                slot: ButtonGroupSlot::First,
            },
            ButtonGroupState::default(),
        );
        assert!(
            contrast(group_sel.fg, group_sel_bg) >= 4.5,
            "{mode:?} ButtonGroup selected contrast too low: {:.2} (fg={:?}, bg={group_sel_bg:?})",
            contrast(group_sel.fg, group_sel_bg),
            group_sel.fg
        );
        assert!(
            contrast(group_idle.fg, group_bg) >= 4.5,
            "{mode:?} ButtonGroup idle contrast too low: {:.2} (fg={:?}, bg={group_bg:?})",
            contrast(group_idle.fg, group_bg),
            group_idle.fg
        );

        let active_accent_min = if mode.is_dark() { 4.5 } else { 3.2 };
        // NavigationBar selected & unselected.
        let nav = theme.navigation_bar_style();
        let nav_bg = over(tint_from_backdrop(nav.backdrop.as_ref().unwrap()), canvas);
        let nav_sel_bg = over(solid_color(&nav.indicator_bg), nav_bg);
        let nav_sel = theme.navigation_bar_item_style(NavigationItemState {
            selected: true,
            ..NavigationItemState::default()
        });
        let nav_idle = theme.navigation_bar_item_style(NavigationItemState::default());
        assert!(
            contrast(nav_sel.fg, nav_sel_bg) >= active_accent_min,
            "{mode:?} NavigationBar selected contrast too low: {:.2} (fg={:?}, bg={nav_sel_bg:?})",
            contrast(nav_sel.fg, nav_sel_bg),
            nav_sel.fg
        );
        assert!(
            contrast(nav_idle.fg, nav_bg) >= 4.5,
            "{mode:?} NavigationBar idle contrast too low: {:.2}",
            contrast(nav_idle.fg, nav_bg)
        );

        // FloatingToolbar selected.
        let tb = theme.floating_toolbar_style();
        let tb_bg = over(tint_from_backdrop(tb.backdrop.as_ref().unwrap()), canvas);
        let tb_sel = theme.floating_toolbar_item_style(NavigationItemState {
            selected: true,
            ..NavigationItemState::default()
        });
        let tb_sel_bg = over(solid_color(&tb_sel.bg), tb_bg);
        assert!(
            contrast(tb_sel.fg, tb_sel_bg) >= 3.0,
            "{mode:?} FloatingToolbar selected contrast too low: {:.2} (fg={:?}, bg={tb_sel_bg:?})",
            contrast(tb_sel.fg, tb_sel_bg),
            tb_sel.fg
        );

        // Segmented selected & unselected.
        let seg = theme.segmented_style(
            SegmentedSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            false,
        );
        let seg_bg = over(tint_from_backdrop(seg.backdrop.as_ref().unwrap()), canvas);
        let seg_sel_bg = over(solid_color(&seg.indicator_bg), seg_bg);
        let seg_sel = theme.segment_item_style(
            SegmentedSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            solor_widgets::SegmentState {
                selected: true,
                ..solor_widgets::SegmentState::default()
            },
        );
        let seg_idle = theme.segment_item_style(
            SegmentedSpec {
                variant: None,
                size: ControlSize::Md,
                full_width: false,
            },
            solor_widgets::SegmentState::default(),
        );
        assert!(
            contrast(seg_sel.fg, seg_sel_bg) >= 4.5,
            "{mode:?} Segmented selected contrast too low: {:.2}",
            contrast(seg_sel.fg, seg_sel_bg)
        );
        assert!(
            contrast(seg_idle.fg, seg_bg) >= 4.5,
            "{mode:?} Segmented idle contrast too low: {:.2}",
            contrast(seg_idle.fg, seg_bg)
        );

        // Tabs selected & unselected.
        let tabs = theme.tabs_style(TabsSpec {
            variant: None,
            size: ControlSize::Md,
        });
        let tabs_bg = over(
            tint_from_backdrop(tabs.list_backdrop.as_ref().unwrap()),
            canvas,
        );
        let tabs_sel_bg = over(solid_color(&tabs.indicator_bg), tabs_bg);
        let tab_sel = theme.tab_item_style(
            TabsSpec {
                variant: None,
                size: ControlSize::Md,
            },
            TabItemState {
                selected: true,
                ..TabItemState::default()
            },
        );
        let tab_idle = theme.tab_item_style(
            TabsSpec {
                variant: None,
                size: ControlSize::Md,
            },
            TabItemState::default(),
        );
        assert!(
            contrast(tab_sel.fg, tabs_sel_bg) >= 4.5,
            "{mode:?} Tabs selected contrast too low: {:.2}",
            contrast(tab_sel.fg, tabs_sel_bg)
        );
        assert!(
            contrast(tab_idle.fg, tabs_bg) >= 4.5,
            "{mode:?} Tabs idle contrast too low: {:.2}",
            contrast(tab_idle.fg, tabs_bg)
        );

        for accent in [0x007aff, 0x5856d6, 0xff2d55, 0xff9500, 0x00c7be] {
            let theme = theme.clone().with_accent(solor::rgb(accent));
            for (hovered, pressed) in [(false, false), (true, false), (true, true)] {
                let link = theme.button_style(
                    ButtonSpec {
                        variant: Some("link"),
                        size: ControlSize::Md,
                        full_width: false,
                        default_action: false,
                        has_label: true,
                        has_icon: false,
                    },
                    ButtonState {
                        hovered,
                        pressed,
                        ..ButtonState::default()
                    },
                );
                let bg = over(solid_color(&link.bg), canvas);
                let ratio = contrast(over(link.label_color, bg), bg);
                assert!(
                    ratio >= 4.5,
                    "{mode:?} Link #{accent:06x} hovered={hovered} pressed={pressed} contrast: {ratio:.2}"
                );
            }
        }
    }
}

#[test]
fn glass_buttons_align_dark_polarity_icon_circle_swell_and_live_pull_light() -> Result<()> {
    fn sample(x: f32, y: f32) -> PointerSample {
        PointerSample {
            id: PointerId(1),
            kind: PointerKind::Mouse,
            position: Origin { x: px(x), y: px(y) },
            modifiers: Modifiers::default(),
        }
    }

    fn luma(px: [u8; 4]) -> f32 {
        0.2126 * f32::from(px[0]) + 0.7152 * f32::from(px[1]) + 0.0722 * f32::from(px[2])
    }

    // 1. Dark Mode Regular button must be luminous frosted glass (brighter than Clear button)
    //    over a dark backdrop, and pressed foreground must remain crisp bright white (>= 0.88 alpha).
    let dark_theme = LiquidGlassTheme::dark();
    let pressed_dark = dark_theme.button_style(
        ButtonSpec {
            variant: None,
            size: ControlSize::Md,
            full_width: false,
            default_action: false,
            has_label: true,
            has_icon: false,
        },
        ButtonState {
            pressed: true,
            ..ButtonState::default()
        },
    );
    assert!(
        pressed_dark.label_color.alpha >= 224,
        "dark mode pressed Regular button label ({:?}) must stay crisp white",
        pressed_dark.label_color
    );

    let mut dark_win = CpuWindow::mount_with_background(
        Ui::new(),
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::dark());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .bg(rgb(0x1f3a68))
                    .child(
                        div()
                            .absolute()
                            .left(px(16.0))
                            .top(px(20.0))
                            .child(Button::new("Regular")),
                    )
                    .child(
                        div()
                            .absolute()
                            .left(px(140.0))
                            .top(px(20.0))
                            .child(Button::new("Clear").variant("clear")),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;
    let size = solor::layout::Size {
        width: px(280.0),
        height: px(100.0),
    };
    let dark_px = {
        let f = dark_win.frame(size, RasterScale::ONE)?;
        f.rgba.as_chunks::<4>().0.to_vec()
    };
    dark_win.frame_submitted()?;
    // Sample near upper-inner glass body (y = 26, above centered text glyphs).
    let reg_luma = luma(dark_px[26 * 280 + 55]);
    let clr_luma = luma(dark_px[26 * 280 + 175]);
    assert!(
        reg_luma > clr_luma + 8.0,
        "Dark Mode Regular glass interior ({reg_luma:.1}) must be brighter than Clear glass ({clr_luma:.1})"
    );

    // 2. Icon-only circular button resolves to 40x40 at ControlSize::Md and blooms wider (~1.40x)
    //    on press than standard labeled pills (~1.185x), while tracking pointer drag light live.
    let icon_bounds = std::rc::Rc::new(std::cell::Cell::new((0.0_f32, 0.0_f32)));
    let icon_bounds_cb = std::rc::Rc::clone(&icon_bounds);
    let mut icon_win = CpuWindow::mount_with_background(
        Ui::new(),
        component(move |cx| {
            let icon_bounds_cb = std::rc::Rc::clone(&icon_bounds_cb);
            let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .relative()
                    .bg(rgb(0x4888d8))
                    .child(
                        div()
                            .absolute()
                            .left(px(40.0))
                            .top(px(30.0))
                            .paint(move |paint_cx| {
                                icon_bounds_cb
                                    .set((paint_cx.size.width.get(), paint_cx.size.height.get()));
                                Ok(())
                            })
                            .child(
                                Button::new("")
                                    .icon(solor_widgets::BuiltinIcon::Search)
                                    .accessible_label("Search"),
                            ),
                    )
                    .into_element(),
            )
        }),
        WindowBackground::Opaque,
    )?;
    let icon_size = solor::layout::Size {
        width: px(160.0),
        height: px(120.0),
    };
    let rest_icon_px = {
        let f = icon_win.frame(icon_size, RasterScale::ONE)?;
        f.rgba.as_chunks::<4>().0.to_vec()
    };
    icon_win.frame_submitted()?;
    assert_eq!(icon_bounds.get(), (40.0, 40.0));

    // Press & drag horizontally right to (92, 50) and advance spring frames (~220 ms).
    icon_win.event(WindowEvent::Pointer(PointerInput::Down(
        sample(60.0, 50.0),
        solor::pointer::PointerButton::Primary,
    )))?;
    icon_win.event(WindowEvent::Pointer(PointerInput::Move(sample(92.0, 50.0))))?;
    for step in 1..=14 {
        icon_win.event(WindowEvent::FrameReady(std::time::Duration::from_millis(
            step * 16,
        )))?;
        let _ = icon_win.frame(icon_size, RasterScale::ONE)?;
        icon_win.frame_submitted()?;
    }
    let held_icon_px = {
        let f = icon_win.frame(icon_size, RasterScale::ONE)?;
        f.rgba.as_chunks::<4>().0.to_vec()
    };
    icon_win.frame_submitted()?;
    // Compact 40x40 circular droplet swells ~1.40x (+8px radius), reaching (60, 26) above the
    // resting top edge (y=30), and steers brighter press shimmer into the right half (76, 36) vs left (44, 36).
    assert!(
        luma(held_icon_px[26 * 160 + 60]) > luma(rest_icon_px[26 * 160 + 60]) + 18.0,
        "compact 40x40 circular icon button should bloom >4px beyond resting top edge: held={:?}, rest={:?}",
        held_icon_px[26 * 160 + 60],
        rest_icon_px[26 * 160 + 60],
    );
    let right_shimmer = luma(held_icon_px[36 * 160 + 76]);
    let left_shimmer = luma(held_icon_px[36 * 160 + 44]);
    assert!(
        right_shimmer > left_shimmer + 6.0,
        "dragging right should steer internal press shimmer live: right={right_shimmer:.1}, left={left_shimmer:.1}"
    );
    Ok(())
}
