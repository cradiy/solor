//! Dedicated cross-platform showcase for every Liquid Glass widget in `solor-liquid-glass`.
use anyhow::Result;
use solor::{
    AbsoluteLength, Context, IntoElement, Length, Rgba, SharedString, Signal, SnapshotTransition,
    Styled, Ui, color_stop, component, div,
    layout::Origin,
    linear_gradient,
    platform::{ColorScheme, WindowHandle, WindowInsets},
    px, rgb, rgba, snapshot_transition,
    style::{BoxShadow, Property},
    text,
    text::TextInputState,
};
use solor_effects::{CrossFade, WaveReveal};
use solor_liquid_glass::{LiquidGlassTheme, dark_palette, light_palette};
use solor_platform::{WindowOptions, run_window_with};
use solor_widgets::{
    Accordion, AccordionItem, ActionButton, ActionButtonPhase, AppBar, Badge, BadgeContent,
    BuiltinIcon, Button, ButtonGroup, ButtonGroupItem, Card, Checkbox, Counter, DateReel,
    DateReelMode, DateReelValue, Dialog, Disclosure, DropdownMenu, FloatingToolbar, MenuItem,
    NavigationBar, NavigationBarItem, Popover, Progress, RadioGroup, RadioOption, SearchBar,
    Segment, Segmented, Select, SelectOption, SlideToConfirm, SlideToConfirmPhase, Slider,
    SliderRange, Switch, Tab, Tabs, Tag, TextInput, ThemeMode, Toast, ToastHandle, ToastHost,
    ToastKind, ToolbarItem, Tooltip, WidgetThemeRuntime, icon::IconSource, provide_widget_theme,
    provide_window_insets,
};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    task::{Poll, Waker},
    time::Duration,
};

const ACCENTS: [(&str, u32); 5] = [
    ("Blue", 0x007aff),
    ("Indigo", 0x5856d6),
    ("Pink", 0xff2d55),
    ("Orange", 0xff9500),
    ("Mint", 0x00c7be),
];

#[derive(Clone, Copy)]
struct ShowcaseState {
    runtime: WidgetThemeRuntime,
    mode: Signal<SharedString>,
    accent: Signal<Rgba>,
    dark: Signal<bool>,
    fg: Signal<Rgba>,
    muted: Signal<Rgba>,
    press_count: Signal<u32>,
    press_readout: Signal<SharedString>,
    segmented: Signal<SharedString>,
    toolbar: Signal<usize>,
    nav: Signal<usize>,
    auto_frost: Signal<bool>,
    vibrant_rim: Signal<bool>,
    popover_rim: Signal<bool>,
    dialog_frost: Signal<bool>,
    exposure: Signal<f64>,
    depth: Signal<f64>,
    menu_checked: Signal<bool>,
    overlay_status: Signal<SharedString>,
    dialog_open: Signal<bool>,
    toast_seq: Signal<usize>,
    select_material: Signal<SharedString>,
    tabs_sel: Signal<SharedString>,
    search: Signal<TextInputState>,
    note_input: Signal<TextInputState>,
    check_blur: Signal<bool>,
    check_rim: Signal<bool>,
    light_preset: Signal<SharedString>,
    group_mode: Signal<SharedString>,
    tag_glass: Signal<bool>,
    tag_frost: Signal<bool>,
    tag_rim: Signal<bool>,
    action_state: Signal<ActionButtonPhase>,
    slide_state: Signal<SlideToConfirmPhase>,
    stop_slide_state: Signal<SlideToConfirmPhase>,
    counter_val: Signal<i64>,
    reel_val: Signal<DateReelValue>,
    scene_scope: Signal<SharedString>,
    scene_live: Signal<bool>,
    scene_hdr: Signal<bool>,
    scene_brilliance: Signal<f64>,
    scene_search: Signal<TextInputState>,
    scene_share_open: Signal<bool>,
}

impl ShowcaseState {
    fn new(cx: &mut Context<'_>) -> Result<Self> {
        let runtime = WidgetThemeRuntime::new(cx, LiquidGlassTheme::light());
        let state_sig = runtime.state_signal();
        let mode = cx.signal(SharedString::from("light"));
        let accent = cx.signal(rgb(ACCENTS[0].1));
        let dark = cx.signal(false);
        let fg = cx
            .derived(move |r| Ok(r.read(state_sig)?.theme.palette().foreground))
            .expect("fg");
        let muted = cx
            .derived(move |r| Ok(r.read(state_sig)?.theme.palette().foreground_secondary))
            .expect("muted");

        Ok(Self {
            runtime,
            mode,
            accent,
            dark,
            fg,
            muted,
            press_count: cx.signal(0),
            press_readout: cx.signal(SharedString::from("Press any glass pill above")),
            segmented: cx.signal(SharedString::from("optics")),
            toolbar: cx.signal(0),
            nav: cx.signal(0),
            auto_frost: cx.signal(true),
            vibrant_rim: cx.signal(true),
            popover_rim: cx.signal(true),
            dialog_frost: cx.signal(true),
            exposure: cx.signal(62.0),
            depth: cx.signal(45.0),
            menu_checked: cx.signal(true),
            overlay_status: cx.signal(SharedString::from("Ready · click an overlay trigger")),
            dialog_open: cx.signal(false),
            toast_seq: cx.signal(0),
            select_material: cx.signal(SharedString::from("regular")),
            tabs_sel: cx.signal(SharedString::from("elevated")),
            search: cx.signal(TextInputState::new("")),
            note_input: cx.signal(TextInputState::new("Adaptive rim light")),
            check_blur: cx.signal(true),
            check_rim: cx.signal(false),
            light_preset: cx.signal(SharedString::from("studio")),
            group_mode: cx.signal(SharedString::from("auto")),
            tag_glass: cx.signal(true),
            tag_frost: cx.signal(true),
            tag_rim: cx.signal(false),
            action_state: cx.signal(ActionButtonPhase::Idle),
            slide_state: cx.signal(SlideToConfirmPhase::Idle),
            stop_slide_state: cx.signal(SlideToConfirmPhase::Idle),
            counter_val: cx.signal(1240),
            reel_val: cx.signal(DateReelValue::new(2026, 6, 15, 14, 30)),
            scene_scope: cx.signal(SharedString::from("months")),
            scene_live: cx.signal(true),
            scene_hdr: cx.signal(false),
            scene_brilliance: cx.signal(68.0),
            scene_search: cx.signal(TextInputState::new("")),
            scene_share_open: cx.signal(false),
        })
    }

    fn sync_theme(self, cx: &mut Context<'_>) -> Result<()> {
        let is_dark = cx.read(self.mode)?.as_str() == "dark";
        let accent = *cx.read(self.accent)?;
        cx.set(self.dark, is_dark)?;
        let (polarity, palette) = if is_dark {
            (ThemeMode::Dark, dark_palette(accent))
        } else {
            (ThemeMode::Light, light_palette(accent))
        };
        self.runtime
            .set(cx, LiquidGlassTheme::with_palette(polarity, palette))
    }

    fn start_theme_transition(
        self,
        transition: &SnapshotTransition,
        origin: [f32; 2],
        next_accent: Option<Rgba>,
        cx: &mut Context<'_>,
    ) -> Result<()> {
        let reduced = cx.read(self.runtime.state_signal())?.reduced_motion;
        let spec = if reduced {
            CrossFade::new().duration(Duration::ZERO).into_spec()
        } else {
            WaveReveal::new()
                .origin(origin[0], origin[1])
                .amplitude(10.0)
                .duration(Duration::from_millis(500))
                .into_spec()
        };
        transition.start(cx, spec, move |cx| {
            if let Some(accent) = next_accent {
                cx.set(self.accent, accent)?;
            }
            self.sync_theme(cx)
        })
    }

    fn record_press(self, label: &'static str, cx: &mut Context<'_>) -> Result<()> {
        let next = *cx.read(self.press_count)? + 1;
        cx.set(self.press_count, next)?;
        cx.set(
            self.press_readout,
            SharedString::from(format!("{label} activated ({next})")),
        )
    }
}

fn atmospheric_backdrop(state: ShowcaseState) -> impl IntoElement {
    let dark = state.dark;
    let accent = state.accent;
    div()
        .absolute()
        .inset(px(0.0))
        .paint(move |cx| {
            let is_dark = *cx.read(dark)?;
            let ac = *cx.read(accent)?;
            let w = cx.size.width.get();
            let h = cx.size.height.get();

            let base_grad = if is_dark {
                linear_gradient(
                    135.0,
                    [
                        color_stop(rgb(0x060b16), 0.0),
                        color_stop(rgb(0x111a34), 0.5),
                        color_stop(rgb(0x0a2536), 1.0),
                    ],
                )?
            } else {
                linear_gradient(
                    135.0,
                    [
                        color_stop(rgb(0xffe6cc), 0.0),
                        color_stop(rgb(0xfbc2eb), 0.45),
                        color_stop(rgb(0xa6c1ee), 1.0),
                    ],
                )?
            };
            cx.fill(cx.size, base_grad);

            let (orb_a, orb_b, orb_c, orb_d, line_col) = if is_dark {
                (
                    Rgba::new(ac.red, ac.green, ac.blue, 165),
                    rgba(0x7c3aed9c),
                    rgba(0x06b6d48e),
                    rgba(0xf43f5e84),
                    rgba(0xffffff26),
                )
            } else {
                (
                    Rgba::new(ac.red, ac.green, ac.blue, 140),
                    rgba(0xff6b6b8c),
                    rgba(0x38bdf89c),
                    rgba(0xfacc158c),
                    rgba(0x0f172a14),
                )
            };

            cx.fill_circle(
                Origin {
                    x: px(w * 0.14),
                    y: px(h * 0.28),
                },
                px(h * 0.28),
                orb_b,
            )?;
            cx.fill_circle(
                Origin {
                    x: px(w * 0.52),
                    y: px(h * 0.48),
                },
                px(h * 0.30),
                orb_a,
            )?;
            cx.fill_circle(
                Origin {
                    x: px(w * 0.86),
                    y: px(h * 0.26),
                },
                px(h * 0.25),
                orb_c,
            )?;
            cx.fill_circle(
                Origin {
                    x: px(w * 0.78),
                    y: px(h * 0.80),
                },
                px(h * 0.26),
                orb_d,
            )?;

            for i in 0..24 {
                let y = h * 0.04 + i as f32 * 32.0;
                let pts: std::rc::Rc<[Origin]> = [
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
                cx.stroke_polyline(pts, px(2.0), line_col)?;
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
        )
        .child(
            div().absolute().left(px(28.0)).bottom(px(80.0)).child(
                text("REFRACTION · FROST · GEL INTERACTION")
                    .text_size(px(26.0))
                    .font_weight(800)
                    .text_color(rgba(0x8899aa2c)),
            ),
        )
}

fn header_bar(
    state: ShowcaseState,
    transition: SnapshotTransition,
    origin: Rc<Cell<[f32; 2]>>,
) -> impl IntoElement {
    let swatch_row = div()
        .flex_row()
        .items_center()
        .gap(px(8.0))
        .children(ACCENTS.map(|(_name, hex)| {
            let color = rgb(hex);
            let transition = transition.clone();
            let origin = Rc::clone(&origin);
            div()
                .size(px(20.0))
                .rounded(px(999.0))
                .bg(color)
                .border(px(2.0))
                .border_color(rgba(0xffffffaa))
                .cursor_pointer()
                .on_click(move |cx| {
                    state.start_theme_transition(&transition, origin.get(), Some(color), cx)
                })
        }));

    let mode_switch = Segmented::new(
        [Segment::new("light", "Light"), Segment::new("dark", "Dark")],
        state.mode,
    )
    .w(px(148.0))
    .on_change(move |_, cx| state.start_theme_transition(&transition, origin.get(), None, cx));

    AppBar::new("Solor · Liquid Glass")
        .safe_area(false)
        .action(swatch_row)
        .action(mode_switch)
}

fn buttons_card(state: ShowcaseState) -> impl IntoElement {
    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Action Pills & Buttons")
        .subtitle("Tinted, Regular, Clear, Destructive & Ghost chrome")
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .items_center()
                .child(
                    Button::new("Primary")
                        .variant("primary")
                        .on_press(move |cx| state.record_press("Primary", cx)),
                )
                .child(Button::new("Regular").on_press(move |cx| state.record_press("Regular", cx)))
                .child(
                    Button::new("Clear")
                        .variant("clear")
                        .on_press(move |cx| state.record_press("Clear", cx)),
                )
                .child(
                    Button::new("")
                        .icon(BuiltinIcon::Search)
                        .accessible_label("Search")
                        .on_press(move |cx| state.record_press("Search", cx)),
                )
                .child(
                    Button::new("Destructive")
                        .variant("destructive")
                        .on_press(move |cx| state.record_press("Destructive", cx)),
                )
                .child(
                    Button::new("Ghost")
                        .variant("ghost")
                        .on_press(move |cx| state.record_press("Ghost", cx)),
                )
                .child(Button::new("Disabled").disabled(true)),
        )
        .child(
            text(state.press_readout)
                .text_size(px(12.0))
                .text_color(state.muted),
        )
}

fn sliding_controls_card(state: ShowcaseState) -> impl IntoElement {
    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Sliding & Tactile Controls")
        .subtitle("Click or drag tabs for magnifying lens; hold Switch/Slider")
        .child(
            Segmented::new(
                [
                    Segment::new("overview", "Overview"),
                    Segment::new("optics", "Optics"),
                    Segment::new("motion", "Motion"),
                    Segment::new("glass", "Glass"),
                ],
                state.segmented,
            )
            .full_width(true),
        )
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .py(px(6.0))
                .gap(px(20.0))
                .items_center()
                .child(Switch::new(state.auto_frost).label("Auto Frost"))
                .child(Switch::new(state.vibrant_rim).label("Specular Rim")),
        )
        .child(
            div()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(text("Exposure").text_size(px(12.5)).text_color(state.fg))
                        .child(
                            Counter::from_f64(state.exposure, 0)
                                .suffix("%")
                                .font_size(px(12.5)),
                        ),
                )
                .child(
                    Slider::new(state.exposure)
                        .accessible_label("Exposure")
                        .w_full()
                        .range(SliderRange::new(0.0, 100.0, None).unwrap()),
                ),
        )
        .child(
            div()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(
                            text("Refraction Depth")
                                .text_size(px(12.5))
                                .text_color(state.fg),
                        )
                        .child(
                            Counter::from_f64(state.depth, 0)
                                .suffix("%")
                                .font_size(px(12.5)),
                        ),
                )
                .child(
                    Slider::new(state.depth)
                        .accessible_label("Refraction Depth")
                        .w_full()
                        .range(SliderRange::new(0.0, 100.0, None).unwrap()),
                ),
        )
}

fn overlays_and_toolbar_card(state: ShowcaseState, toast_handle: ToastHandle) -> impl IntoElement {
    let toolbar = FloatingToolbar::new(
        state.toolbar,
        [
            ToolbarItem::new(0_usize, "Inspect").icon(BuiltinIcon::Search),
            ToolbarItem::new(1_usize, "Visible").icon(BuiltinIcon::Eye),
            ToolbarItem::new(2_usize, "Confirm").icon(BuiltinIcon::Check),
        ],
    );

    let popover = Popover::new("Glass Popover", move |trigger| {
        div()
            .flex_col()
            .gap(px(10.0))
            .child(
                text("Floating popovers inherit frosted Liquid Glass automatically.")
                    .text_size(px(13.0))
                    .text_color(state.muted),
            )
            .child(Switch::new(state.popover_rim).label("Keep specular rim"))
            .child(div().flex_row().justify_end().child(
                Button::new("Done").variant("primary").on_press(move |cx| {
                    cx.set(
                        state.overlay_status,
                        SharedString::from("Popover dismissed"),
                    )?;
                    trigger.close(cx)
                }),
            ))
    })
    .title("Optical Inspector")
    .description("Light & Dark adaptive surface");

    let menu = DropdownMenu::new(
        "Glass Menu",
        vec![
            MenuItem::section("Material"),
            MenuItem::action("Apply Regular Frost", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Menu · Regular Frost selected"),
                )
            })
            .icon(BuiltinIcon::Check),
            MenuItem::action("Reset Parameters", move |cx| {
                cx.set(state.exposure, 62.0)?;
                cx.set(state.depth, 45.0)?;
                cx.set(
                    state.overlay_status,
                    SharedString::from("Menu · Sliders reset"),
                )
            }),
            MenuItem::separator(),
            MenuItem::checkbox(
                "Dynamic Highlight",
                state.menu_checked,
                move |checked, cx| {
                    cx.set(state.menu_checked, checked)?;
                    cx.set(
                        state.overlay_status,
                        SharedString::from(format!("Menu · Highlight = {checked}")),
                    )
                },
            ),
        ],
    )
    .variant("menu");

    let dropdown = DropdownMenu::new(
        "Dropdown Menu",
        vec![
            MenuItem::section("Blend Mode"),
            MenuItem::action("Regular Frosted", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Dropdown · Regular Frosted"),
                )
            })
            .icon(BuiltinIcon::Check),
            MenuItem::action("Clear Optical", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Dropdown · Clear Optical"),
                )
            }),
            MenuItem::separator(),
            MenuItem::action("Restore Defaults", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Dropdown · Restored defaults"),
                )
            }),
        ],
    );

    let dialog_btn = Button::new("Open Dialog")
        .variant("clear")
        .on_press(move |cx| cx.set(state.dialog_open, true));

    let select = Select::new(
        state.select_material,
        vec![
            SelectOption::new("regular", "Regular Glass"),
            SelectOption::new("clear", "Clear Optical"),
            SelectOption::new("tinted", "Accent Tinted"),
        ],
    )
    .w(Length::from(px(176.0)))
    .on_change(move |val, cx| {
        cx.set(
            state.overlay_status,
            SharedString::from(format!("Select · {val} glass")),
        )
    });

    let tooltip_btn = Tooltip::new(
        "Translucent frosted glass hint",
        Button::new("Hover Tooltip").variant("ghost"),
    );

    let toast_btn = Button::new("Show Toast").on_press(move |cx| {
        let next = *cx.read(state.toast_seq)?;
        cx.set(state.toast_seq, next + 1)?;
        let (kind, title, desc) = match next % 4 {
            0 => (
                ToastKind::Success,
                "Glass Preset Applied",
                "Frosted backdrop & specular rim synced.",
            ),
            1 => (
                ToastKind::Info,
                "Optical Layer Active",
                "Refraction pass running on canvas.",
            ),
            2 => (
                ToastKind::Warning,
                "High Frost Density",
                "Contrast compensation automatically enabled.",
            ),
            _ => (
                ToastKind::Error,
                "Clip Overflow Clamped",
                "Popup anchored safely within viewport.",
            ),
        };
        toast_handle.show(Toast::new(title).description(desc).kind(kind), cx)?;
        cx.set(
            state.overlay_status,
            SharedString::from(format!("Toast · {title}")),
        )
    });

    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Toolbars & Glass Overlays")
        .subtitle("Toolbar, Popover, Menu, Dropdown, Select, Tooltip, Toast & Dialog")
        .child(div().flex_row().items_center().child(toolbar))
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .items_center()
                .child(popover)
                .child(menu)
                .child(dropdown)
                .child(dialog_btn),
        )
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .gap(px(10.0))
                .items_center()
                .child(select)
                .child(tooltip_btn)
                .child(toast_btn),
        )
        .child(
            text(state.overlay_status)
                .text_size(px(12.0))
                .text_color(state.muted),
        )
}

fn hierarchy_card(state: ShowcaseState) -> impl IntoElement {
    let tabs = Tabs::new(
        [
            Tab::new("elevated", "Elevated Glass").panel(
                Card::new()
                    .variant("elevated")
                    .title("Elevated Glass Card")
                    .subtitle("Floating containers use Regular frost + rim glint.")
                    .child(
                        text("Best suited for sidebars, toolbars, media bars, and popovers.")
                            .text_size(px(12.5))
                            .text_color(state.muted),
                    ),
            ),
            Tab::new("calm", "Calm Content").panel(
                Card::new()
                    .variant("outlined")
                    .title("Calm Reading Card")
                    .subtitle("Primary content stays opaque & high-contrast.")
                    .child(
                        text(
                            "Tables, forms, and long-form text avoid background refraction noise.",
                        )
                        .text_size(px(12.5))
                        .text_color(state.muted),
                    ),
            ),
            Tab::new("optics", "Optics Notes").panel(
                div()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        text("Sliding Lens Optics")
                            .text_size(px(14.0))
                            .font_weight(600)
                            .text_color(state.fg),
                    )
                    .child(
                        text("Press and drag across tab pills to stretch the optical lens.")
                            .text_size(px(12.5))
                            .text_color(state.muted),
                    ),
            ),
        ],
        state.tabs_sel,
    );

    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Tabs & Surface Hierarchy")
        .subtitle("Floating glass capsule tabs with sliding optical lens")
        .child(tabs)
}

fn inputs_and_selection_card(state: ShowcaseState) -> impl IntoElement {
    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Inputs, Selection & Button Groups")
        .subtitle("Glass inputs, capped checkboxes/radios & shared button group")
        .child(
            SearchBar::new(state.search)
                .w_full()
                .placeholder("Search Liquid Glass components..."),
        )
        .child(
            TextInput::new(state.note_input)
                .w_full()
                .placeholder("Custom surface note"),
        )
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .gap(px(16.0))
                .items_center()
                .child(Checkbox::new(state.check_blur).label("Backdrop Blur"))
                .child(Checkbox::new(state.check_rim).label("Chromatic Rim")),
        )
        .child(
            RadioGroup::new(
                [
                    RadioOption::new("studio", "Studio Light"),
                    RadioOption::new("ambient", "Ambient"),
                    RadioOption::new("crisp", "Crisp Edge"),
                ],
                state.light_preset,
            )
            .accessible_label("Lighting preset"),
        )
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .gap(px(12.0))
                .items_center()
                .child(ButtonGroup::new(
                    state.group_mode,
                    [
                        ButtonGroupItem::new(SharedString::from("auto"), "Auto"),
                        ButtonGroupItem::new(SharedString::from("day"), "Daylight"),
                        ButtonGroupItem::new(SharedString::from("night"), "Midnight"),
                    ],
                ))
                .child(div().flex_1().min_w(px(120.0)).child(Progress::new(0.68))),
        )
}

fn badges_tags_disclosure_card(state: ShowcaseState) -> impl IntoElement {
    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Badges, Tags & Disclosure")
        .subtitle("Tinted glass badges, disclosure & parted glass accordion")
        .child(
            div()
                .flex_row()
                .flex_wrap()
                .gap(px(8.0))
                .items_center()
                .child(Badge::new(BadgeContent::Count(12)))
                .child(Badge::new(BadgeContent::Count(4)).variant("secondary"))
                .child(Badge::new(BadgeContent::Dot))
                .child(Tag::new("Glass").selected(state.tag_glass))
                .child(Tag::new("Frost").selected(state.tag_frost))
                .child(Tag::new("Rim").selected(state.tag_rim)),
        )
        .child(
            Disclosure::new(
                "Optical Pipeline Details",
                text("Background capture -> Kawase blur -> Edge rim & Fresnel dispersion.")
                    .text_size(px(12.5))
                    .text_color(state.muted),
            )
            .variant("bordered")
            .default_open(true),
        )
        .child(
            Accordion::new([
                AccordionItem::new(
                    "refraction",
                    "Refraction Layer",
                    text("Interactive controls track pointer rim highlights smoothly.")
                        .text_size(px(12.5))
                        .text_color(state.muted),
                ),
                AccordionItem::new(
                    "cpu",
                    "CPU Fast Path",
                    text("Unchanged surfaces hit bounded region cache during overlays.")
                        .text_size(px(12.5))
                        .text_color(state.muted),
                ),
            ])
            .variant("bordered")
            .default_expanded(["cpu"]),
        )
}

fn action_slide_counter_card(
    state: ShowcaseState,
    cx: &mut Context<'_>,
) -> impl IntoElement + use<> {
    let any_pending = cx
        .derived(move |r| {
            Ok(*r.read(state.action_state)? == ActionButtonPhase::Pending
                || *r.read(state.slide_state)? == SlideToConfirmPhase::Pending)
        })
        .expect("action/slide pending");
    let action_started: Rc<Cell<Option<Duration>>> = Rc::new(Cell::new(None));
    let slide_started: Rc<Cell<Option<Duration>>> = Rc::new(Cell::new(None));

    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Action, Slide & Counter")
        .subtitle("Droplet merge button, lens slide-to-confirm & rolling digit drum")
        .child(
            div()
                .flex_col()
                .gap(px(14.0))
                .on_frame_when(any_pending, {
                    let action_started = Rc::clone(&action_started);
                    let slide_started = Rc::clone(&slide_started);
                    move |now, cx| {
                        if *cx.read(state.action_state)? == ActionButtonPhase::Pending {
                            let start = match action_started.get() {
                                Some(t) => t,
                                None => {
                                    action_started.set(Some(now));
                                    now
                                }
                            };
                            if now.saturating_sub(start) >= Duration::from_millis(850) {
                                action_started.set(None);
                                cx.set(state.action_state, ActionButtonPhase::Success)?;
                            }
                        } else {
                            action_started.set(None);
                        }

                        if *cx.read(state.slide_state)? == SlideToConfirmPhase::Pending {
                            let start = match slide_started.get() {
                                Some(t) => t,
                                None => {
                                    slide_started.set(Some(now));
                                    now
                                }
                            };
                            if now.saturating_sub(start) >= Duration::from_millis(850) {
                                slide_started.set(None);
                                cx.set(state.slide_state, SlideToConfirmPhase::Success)?;
                            }
                        } else {
                            slide_started.set(None);
                        }
                        Ok(())
                    }
                })
                .child(
                    div()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(12.0))
                        .child(
                            ActionButton::new("Deploy Release", state.action_state)
                                .pending_label("Deploying...")
                                .success_label("Deployed")
                                .variant("primary")
                                .reset_after(Duration::from_millis(1600))
                                .on_action(move |cx| {
                                    cx.set(state.action_state, ActionButtonPhase::Pending)
                                }),
                        )
                        .child(Button::new("Reset").variant("ghost").on_press({
                            let action_started = Rc::clone(&action_started);
                            let slide_started = Rc::clone(&slide_started);
                            move |cx| {
                                action_started.set(None);
                                slide_started.set(None);
                                cx.set(state.action_state, ActionButtonPhase::Idle)?;
                                cx.set(state.slide_state, SlideToConfirmPhase::Idle)
                            }
                        })),
                )
                .child(
                    SlideToConfirm::new("Slide to unlock", state.slide_state)
                        .pending_label("Authorizing...")
                        .success_label("Unlocked")
                        .reset_after(Duration::from_millis(1600))
                        .on_confirm(move |cx| {
                            cx.set(state.slide_state, SlideToConfirmPhase::Pending)
                        }),
                )
                .child({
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
                    SlideToConfirm::new("Slide to stop", state.stop_slide_state)
                        .fill(false)
                        .variant("neutral")
                        .track_height(px(72.0))
                        .icon(stop_icon)
                        .success_label("Stopped")
                        .reset_after(Duration::from_millis(2600))
                        .w(px(280.0))
                        .on_confirm(move |cx| {
                            cx.set(state.stop_slide_state, SlideToConfirmPhase::Success)
                        })
                })
                .child(
                    div()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            Button::new("Back")
                                .icon(BuiltinIcon::ChevronLeft)
                                .reveal_label_on_hover(true)
                                .on_press(move |cx| {
                                    cx.set(state.press_readout, SharedString::from("Pressed Back"))
                                }),
                        )
                        .child(Button::new("Archive").icon(BuiltinIcon::Check))
                        .child(
                            Button::new("Snooze")
                                .icon(BuiltinIcon::Calendar)
                                .variant("primary")
                                .reveal_label_on_hover(true)
                                .on_press(move |cx| {
                                    cx.set(
                                        state.press_readout,
                                        SharedString::from("Pressed Snooze"),
                                    )
                                }),
                        )
                        .child(
                            Button::new("Details")
                                .icon(BuiltinIcon::Info)
                                .reveal_label_on_hover(true)
                                .reveal_keep_icon(false)
                                .on_press(move |cx| {
                                    cx.set(
                                        state.press_readout,
                                        SharedString::from("Pressed Details"),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .pt(px(4.0))
                        .child(
                            Counter::new(Property::from_signal(state.counter_val, |&v| v))
                                .prefix("$")
                                .grouping(true)
                                .font_size(px(28.0)),
                        )
                        .child(
                            div()
                                .flex_row()
                                .gap(px(6.0))
                                .child(Button::new("-100").on_press(move |cx| {
                                    let cur = *cx.read(state.counter_val)?;
                                    cx.set(state.counter_val, cur - 100)
                                }))
                                .child(Button::new("+1").on_press(move |cx| {
                                    let cur = *cx.read(state.counter_val)?;
                                    cx.set(state.counter_val, cur + 1)
                                }))
                                .child(Button::new("+250").variant("primary").on_press(
                                    move |cx| {
                                        let cur = *cx.read(state.counter_val)?;
                                        cx.set(state.counter_val, cur + 250)
                                    },
                                )),
                        ),
                ),
        )
}

fn date_reel_card(state: ShowcaseState, cx: &mut Context<'_>) -> impl IntoElement + use<> {
    let iso_text = cx
        .derived(move |r| {
            Ok(SharedString::from(
                r.read(state.reel_val)?.format_iso(DateReelMode::DateTime),
            ))
        })
        .expect("date reel iso readout");

    Card::new()
        .variant("glass")
        .flex_1()
        .min_w(px(320.0))
        .flex_shrink(0.0)
        .title("Date & Time Reel")
        .subtitle("3D cylindrical drum picker with momentum, wheel & arrow keys")
        .child(
            div()
                .flex_col()
                .gap(px(12.0))
                .items_start()
                .child(
                    DateReel::new(state.reel_val)
                        .mode(DateReelMode::DateTime)
                        .min_year(2020)
                        .max_year(2032),
                )
                .child(
                    div()
                        .w_full()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(text(iso_text).text_size(px(12.5)).text_color(state.muted))
                        .child(
                            div()
                                .flex_row()
                                .gap(px(6.0))
                                .child(Button::new("Nowish").on_press(move |cx| {
                                    cx.set(state.reel_val, DateReelValue::new(2026, 6, 15, 14, 30))
                                }))
                                .child(Button::new("Leap Day").on_press(move |cx| {
                                    cx.set(state.reel_val, DateReelValue::new(2024, 2, 29, 9, 15))
                                }))
                                .child(Button::new("Midnight").on_press(move |cx| {
                                    cx.set(state.reel_val, DateReelValue::new(2026, 12, 31, 0, 0))
                                })),
                        ),
                ),
        )
}

fn photo_mosaic_tile(
    c0: u32,
    c1: u32,
    accent: u32,
    tag: &'static str,
    height: f32,
) -> impl IntoElement {
    div()
        .flex_1()
        .h(px(height))
        .rounded(px(18.0))
        .overflow_hidden()
        .relative()
        .paint(move |cx| {
            let grad =
                linear_gradient(135.0, [color_stop(rgb(c0), 0.0), color_stop(rgb(c1), 1.0)])?;
            cx.fill(cx.size, grad);
            let w = cx.size.width.get();
            let h = cx.size.height.get();
            let cr = w.min(h) * 0.30;
            let ac = rgb(accent);
            cx.fill_circle(
                Origin {
                    x: px(w - cr * 1.3),
                    y: px(cr * 1.45),
                },
                px(cr),
                Rgba::new(ac.red, ac.green, ac.blue, 199),
            )?;
            for i in 0..5 {
                let y = 24.0 + i as f32 * 28.0;
                let pts: Rc<[Origin]> = [
                    Origin {
                        x: px(-10.0),
                        y: px(y + 26.0),
                    },
                    Origin {
                        x: px(w + 10.0),
                        y: px(y - 14.0),
                    },
                ]
                .into();
                cx.stroke_polyline(pts, px(2.0), rgba(0xffffff3d))?;
            }
            Ok(())
        })
        .child(
            div().absolute().left(px(12.0)).bottom(px(10.0)).child(
                text(tag)
                    .text_size(px(12.5))
                    .font_weight(700)
                    .text_color(rgba(0xffffffeb)),
            ),
        )
}

fn ios_photos_scene(
    state: ShowcaseState,
    insets_sig: Signal<WindowInsets>,
    cx: &mut Context<'_>,
) -> impl IntoElement + use<> {
    let top_chrome_y = Property::from_signal(insets_sig, |i: &WindowInsets| {
        AbsoluteLength::from(px((i.safe_area.top.get() - 4.0).max(16.0)))
    });
    let scope_y = Property::from_signal(insets_sig, |i: &WindowInsets| {
        AbsoluteLength::from(px((i.safe_area.top.get() - 4.0).max(16.0) + 52.0))
    });
    let inspector_top = Property::from_signal(insets_sig, |i: &WindowInsets| {
        AbsoluteLength::from(px((i.safe_area.top.get() - 4.0).max(16.0) + 398.0))
    });
    let search_top = Property::from_signal(insets_sig, |i: &WindowInsets| {
        AbsoluteLength::from(px((i.safe_area.top.get() - 4.0).max(16.0) + 620.0))
    });
    let pad_left = Property::from_signal(insets_sig, |i: &WindowInsets| {
        AbsoluteLength::from(px(i.safe_area.left.get() + 16.0))
    });
    let pad_right = Property::from_signal(insets_sig, |i: &WindowInsets| {
        AbsoluteLength::from(px(i.safe_area.right.get() + 16.0))
    });
    let mosaic_top = Property::from_signal(insets_sig, |i: &WindowInsets| {
        AbsoluteLength::from(px((i.safe_area.top.get() - 10.0).max(12.0)))
    });
    let bg_color = cx
        .derived(move |r| {
            Ok(if *r.read(state.dark)? {
                rgb(0x090d16)
            } else {
                rgb(0xf2f4f8)
            })
        })
        .expect("scene bg");

    let actions_menu = DropdownMenu::new(
        "Actions",
        vec![
            MenuItem::section("Photo Options"),
            MenuItem::action("Favorite Memory", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Scene · Favorite Memory"),
                )
            })
            .icon(BuiltinIcon::Check),
            MenuItem::action("Duplicate Photo", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Scene · Duplicate Photo"),
                )
            })
            .icon(BuiltinIcon::Plus),
            MenuItem::action("Copy Edits", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Scene · Copy Edits"),
                )
            })
            .icon(BuiltinIcon::Eye),
            MenuItem::separator(),
            MenuItem::action("Hide Photo", move |cx| {
                cx.set(
                    state.overlay_status,
                    SharedString::from("Scene · Hide Photo"),
                )
            })
            .icon(BuiltinIcon::CircleX),
        ],
    )
    .variant("menu");

    let inspector = Card::new()
        .variant("glass")
        .w_full()
        .child(
            div()
                .w_full()
                .flex_row()
                .justify_between()
                .items_center()
                .child(
                    div()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            text("Kyoto Blossoms · Live")
                                .text_size(px(16.5))
                                .font_weight(700)
                                .text_color(state.fg),
                        )
                        .child(
                            text("RAW · 48 MP · f/1.78")
                                .text_size(px(12.5))
                                .font_weight(500)
                                .text_color(state.muted),
                        ),
                )
                .child(
                    Button::new("Reset")
                        .variant("clear")
                        .size(solor_widgets::ControlSize::Sm)
                        .on_press(move |cx| cx.set(state.scene_brilliance, 68.0)),
                ),
        )
        .child(
            div()
                .flex_row()
                .gap(px(24.0))
                .py(px(4.0))
                .items_center()
                .child(Switch::new(state.scene_live).label("Live"))
                .child(Switch::new(state.scene_hdr).label("HDR")),
        )
        .child(
            div()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .flex_row()
                        .justify_between()
                        .items_center()
                        .child(text("Brilliance").text_size(px(13.0)).text_color(state.fg))
                        .child(
                            Counter::from_f64(state.scene_brilliance, 0)
                                .suffix("%")
                                .font_size(px(13.0)),
                        ),
                )
                .child(
                    Slider::new(state.scene_brilliance)
                        .accessible_label("Brilliance")
                        .w_full()
                        .range(SliderRange::new(0.0, 100.0, None).unwrap()),
                ),
        );

    div()
        .absolute()
        .inset(px(0.0))
        .bg(Property::from_signal(bg_color, |&c| c))
        .child(
            div()
                .absolute()
                .inset(px(0.0))
                .pt(mosaic_top)
                .pl(pad_left.clone())
                .pr(pad_right.clone())
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .w_full()
                        .flex_row()
                        .gap(px(8.0))
                        .child(photo_mosaic_tile(
                            0x0d5c3b,
                            0x22c55e,
                            0xfacc15,
                            "FOREST · RAW",
                            186.0,
                        ))
                        .child(photo_mosaic_tile(
                            0x0369a1,
                            0x38bdf8,
                            0xe0f2fe,
                            "ICELAND · LIVE",
                            186.0,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .flex_row()
                        .gap(px(8.0))
                        .child(photo_mosaic_tile(
                            0x9d174d,
                            0xf43f5e,
                            0xfda4af,
                            "KYOTO · HDR",
                            190.0,
                        ))
                        .child(photo_mosaic_tile(
                            0xc2410c,
                            0xfbbf24,
                            0x312e81,
                            "SAHARA · 4K",
                            190.0,
                        )),
                )
                .child(
                    div()
                        .w_full()
                        .flex_row()
                        .gap(px(8.0))
                        .child(photo_mosaic_tile(
                            0x1e1b4b,
                            0x6366f1,
                            0xe0e7ff,
                            "ALPINE · NIGHT",
                            200.0,
                        ))
                        .child(photo_mosaic_tile(
                            0x0f766e,
                            0x2dd4bf,
                            0xfb7185,
                            "CORAL · MACRO",
                            200.0,
                        )),
                )
                .child(div().w_full().flex_row().child(photo_mosaic_tile(
                    0x581c87,
                    0xec4899,
                    0xf59e0b,
                    "248 PHOTOS · 18 LIVE MEMORIES",
                    208.0,
                ))),
        )
        .child(
            div()
                .absolute()
                .top(top_chrome_y)
                .left(pad_left.clone())
                .right(pad_right.clone())
                .flex_row()
                .justify_between()
                .items_center()
                .child(
                    Button::new("Albums")
                        .icon(BuiltinIcon::ChevronLeft)
                        .on_press(move |cx| cx.set(state.nav, 0)),
                )
                .child(
                    div()
                        .flex_row()
                        .gap(px(8.0))
                        .items_center()
                        .child(actions_menu)
                        .child(
                            Button::new("Share")
                                .variant("primary")
                                .on_press(move |cx| cx.set(state.scene_share_open, true)),
                        ),
                ),
        )
        .child(
            div()
                .absolute()
                .top(scope_y)
                .left(pad_left.clone())
                .right(pad_right.clone())
                .child(
                    Segmented::new(
                        [
                            Segment::new("years", "Years"),
                            Segment::new("months", "Months"),
                            Segment::new("days", "Days"),
                            Segment::new("all", "All"),
                        ],
                        state.scene_scope,
                    )
                    .full_width(true),
                ),
        )
        .child(
            div()
                .absolute()
                .top(inspector_top)
                .left(pad_left.clone())
                .right(pad_right.clone())
                .child(inspector),
        )
        .child(
            div()
                .absolute()
                .top(search_top)
                .left(pad_left)
                .right(pad_right)
                .flex_row()
                .gap(px(8.0))
                .items_center()
                .child(
                    div().flex_1().child(
                        SearchBar::new(state.scene_search)
                            .w_full()
                            .placeholder("Search Photos, Places..."),
                    ),
                )
                .child(
                    Button::new("")
                        .icon(BuiltinIcon::Plus)
                        .w(px(42.0))
                        .h(px(42.0))
                        .accessible_label("New Album"),
                ),
        )
}

fn bottom_nav(state: ShowcaseState) -> impl IntoElement {
    let dock_shadows: Rc<[BoxShadow]> = Rc::from([
        BoxShadow::new(px(0.0), px(10.0), rgba(0x00000028)).blur(px(26.0)),
        BoxShadow::new(px(0.0), px(2.0), rgba(0x0000001a)).blur(px(8.0)),
    ]);
    div()
        .w_full()
        .flex_shrink(0.0)
        .flex_row()
        .justify_center()
        .pointer_events(solor::style::PointerEvents::None)
        .child(
            NavigationBar::new(
                state.nav,
                [
                    NavigationBarItem::new(0_usize, "Showcase").icon(BuiltinIcon::Search),
                    NavigationBarItem::new(1_usize, "Controls").icon(BuiltinIcon::Eye),
                    NavigationBarItem::new(2_usize, "Overlays").icon(BuiltinIcon::Calendar),
                    NavigationBarItem::new(3_usize, "Hierarchy").icon(BuiltinIcon::Info),
                ],
            )
            .safe_area(false)
            .w_full()
            .max_w(px(420.0))
            .pointer_events(solor::style::PointerEvents::Auto)
            .shadow(dock_shadows)
            .on_change(move |idx, cx| {
                let name = match *idx {
                    0 => "Showcase",
                    1 => "Controls",
                    2 => "Overlays",
                    _ => "Hierarchy",
                };
                cx.set(
                    state.overlay_status,
                    SharedString::from(format!("Dock · {name} selected")),
                )
            }),
        )
}

struct InsetSync {
    insets: WindowInsets,
    dirty: bool,
    waker: Option<Waker>,
}

fn bind_window_insets(window: &WindowHandle, cx: &mut Context<'_>) -> Signal<WindowInsets> {
    let initial = window.insets().unwrap_or_default();
    let signal = cx.signal(initial);
    let sync = Rc::new(RefCell::new(InsetSync {
        insets: initial,
        dirty: false,
        waker: None,
    }));
    let observed = Rc::clone(&sync);
    window
        .observe_insets(move |insets| {
            let mut state = observed.borrow_mut();
            if state.insets != insets {
                state.insets = insets;
                state.dirty = true;
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            }
        })
        .bind_to(cx);
    cx.spawn(move |async_cx| async move {
        let mut current = initial;
        loop {
            let next = std::future::poll_fn(|task_cx| {
                let mut state = sync.borrow_mut();
                if state.dirty {
                    state.dirty = false;
                    Poll::Ready(state.insets)
                } else {
                    state.waker = Some(task_cx.waker().clone());
                    Poll::Pending
                }
            })
            .await;
            if next != current {
                current = next;
                async_cx.set(signal, current)?;
            }
        }
    });
    signal
}

fn bind_system_color_scheme(
    window: &WindowHandle,
    state: ShowcaseState,
    cx: &mut Context<'_>,
) -> Result<()> {
    struct SchemeSync {
        dark: bool,
        dirty: bool,
        waker: Option<Waker>,
    }
    let initial_dark = window.color_scheme() == Some(ColorScheme::Dark);
    if initial_dark {
        cx.set(state.mode, SharedString::from("dark"))?;
        state.sync_theme(cx)?;
    }
    let sync = Rc::new(RefCell::new(SchemeSync {
        dark: initial_dark,
        dirty: false,
        waker: None,
    }));
    let observed = Rc::clone(&sync);
    window
        .observe_color_scheme(move |scheme| {
            let next_dark = scheme == Some(ColorScheme::Dark);
            let mut st = observed.borrow_mut();
            if st.dark != next_dark {
                st.dark = next_dark;
                st.dirty = true;
                if let Some(waker) = st.waker.take() {
                    waker.wake();
                }
            }
        })
        .bind_to(cx);
    cx.spawn(move |async_cx| async move {
        loop {
            let next_dark = std::future::poll_fn(|task_cx| {
                let mut st = sync.borrow_mut();
                if st.dirty {
                    st.dirty = false;
                    Poll::Ready(st.dark)
                } else {
                    st.waker = Some(task_cx.waker().clone());
                    Poll::Pending
                }
            })
            .await;
            let accent = async_cx.read(state.accent, |&a| a)?;
            let mode_str = if next_dark { "dark" } else { "light" };
            async_cx.set(state.mode, SharedString::from(mode_str))?;
            async_cx.set(state.dark, next_dark)?;
            let (polarity, palette) = if next_dark {
                (ThemeMode::Dark, dark_palette(accent))
            } else {
                (ThemeMode::Light, light_palette(accent))
            };
            async_cx.update_in_place(state.runtime.state_signal(), |ts| {
                ts.theme = Rc::new(LiquidGlassTheme::with_palette(polarity, palette));
            })?;
        }
    });
    Ok(())
}

#[solor_platform::main]
fn main() -> Result<()> {
    run_window_with(
        WindowOptions::new("Solor · Liquid Glass Theme Showcase")
            .size(px(1100.0), px(820.0))
            .min_size(px(860.0), px(640.0)),
        Ui::new(),
        |window| {
            component(move |cx| {
                let insets_sig = bind_window_insets(&window, cx);
                let state = ShowcaseState::new(cx).expect("showcase state");
                bind_system_color_scheme(&window, state, cx).expect("color scheme sync");
                let toast_handle = ToastHandle::new(cx);
                let theme_transition = SnapshotTransition::new(cx);
                theme_transition.prewarm(WaveReveal::new().into_spec().shader);
                let transition_origin = Rc::new(Cell::new([0.38_f32, 0.05_f32]));
                let hover_origin = Rc::clone(&transition_origin);

                let bar_top = Property::from_signal(insets_sig, |i: &WindowInsets| {
                    AbsoluteLength::from(px((i.safe_area.top.get() + 4.0).max(16.0)))
                });
                let bar_bottom = Property::from_signal(insets_sig, |i: &WindowInsets| {
                    AbsoluteLength::from(px((i.safe_area.bottom.get() - 10.0).max(14.0)))
                });
                let pad_left = Property::from_signal(insets_sig, |i: &WindowInsets| {
                    AbsoluteLength::from(px(i.safe_area.left.get() + 16.0))
                });
                let pad_right = Property::from_signal(insets_sig, |i: &WindowInsets| {
                    AbsoluteLength::from(px(i.safe_area.right.get() + 16.0))
                });
                let scroll_pad_top = Property::from_signal(insets_sig, |i: &WindowInsets| {
                    AbsoluteLength::from(px((i.safe_area.top.get() + 4.0).max(16.0) + 72.0))
                });
                let scroll_pad_bottom = Property::from_signal(insets_sig, |i: &WindowInsets| {
                    AbsoluteLength::from(px((i.safe_area.bottom.get() - 10.0).max(14.0) + 104.0))
                });

                let is_scene_tab = cx
                    .derived(move |r| Ok(*r.read(state.nav)? == 1))
                    .expect("is scene tab");
                let is_catalog_tab = cx
                    .derived(move |r| Ok(*r.read(state.nav)? != 1))
                    .expect("is catalog tab");

                let share_dialog = Dialog::new(state.scene_share_open)
                    .show_close_button(false)
                    .width(px(312.0))
                    .title("Share “Kyoto Trip”?")
                    .description(
                        "Include Live Photo motion and location metadata for 24 selected photos.",
                    )
                    .footer(move || {
                        div()
                            .w_full()
                            .flex_row()
                            .gap(px(10.0))
                            .child(
                                Button::new("Cancel")
                                    .flex_1()
                                    .on_press(move |cx| cx.set(state.scene_share_open, false)),
                            )
                            .child(
                                Button::new("Share")
                                    .variant("primary")
                                    .flex_1()
                                    .on_press(move |cx| cx.set(state.scene_share_open, false)),
                            )
                    });

                let dialog = Dialog::new(state.dialog_open)
                    .title("Liquid Glass Dialog")
                    .description("Backdrop-blurred modal sheet styled by LiquidGlassTheme.")
                    .body(move || {
                        div()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                text("Modals preserve crisp foreground typography on top of Regular glass.")
                                    .text_size(px(13.5))
                                    .text_color(state.fg),
                            )
                            .child(Switch::new(state.dialog_frost).label("Adaptive frost mix"))
                    })
                    .footer(move || {
                        div()
                            .w_full()
                            .flex_row()
                            .justify_end()
                            .gap(px(8.0))
                            .child(Button::new("Cancel").variant("ghost").on_press(move |cx| {
                                cx.set(state.overlay_status, SharedString::from("Dialog cancelled"))?;
                                cx.set(state.dialog_open, false)
                            }))
                            .child(Button::new("Apply").variant("primary").on_press(move |cx| {
                                cx.set(
                                    state.overlay_status,
                                    SharedString::from("Dialog · Settings applied"),
                                )?;
                                cx.set(state.dialog_open, false)
                            }))
                    });

                provide_window_insets(
                    insets_sig,
                    provide_widget_theme(
                        state.runtime,
                        snapshot_transition(
                            theme_transition.clone(),
                            div()
                                .w_full()
                                .h_full()
                                .relative()
                                .overflow_hidden()
                                .child(atmospheric_backdrop(state))
                                .child_when(is_catalog_tab, {
                                    let pad_left = pad_left.clone();
                                    let pad_right = pad_right.clone();
                                    let toast_handle = toast_handle.clone();
                                    move || {
                                        div().absolute().inset(px(0.0)).overflow_y_scroll().child(
                                            div()
                                                .w_full()
                                                .flex_col()
                                                .gap(px(16.0))
                                                .pt(scroll_pad_top.clone())
                                                .pb(scroll_pad_bottom.clone())
                                                .pl(pad_left.clone())
                                                .pr(pad_right.clone())
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex_shrink(0.0)
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .gap(px(16.0))
                                                        .items_stretch()
                                                        .child(buttons_card(state))
                                                        .child(sliding_controls_card(state)),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex_shrink(0.0)
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .gap(px(16.0))
                                                        .items_stretch()
                                                        .child(overlays_and_toolbar_card(
                                                            state,
                                                            toast_handle.clone(),
                                                        ))
                                                        .child(hierarchy_card(state)),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex_shrink(0.0)
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .gap(px(16.0))
                                                        .items_stretch()
                                                        .child(inputs_and_selection_card(state))
                                                        .child(badges_tags_disclosure_card(state)),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .flex_shrink(0.0)
                                                        .flex_row()
                                                        .flex_wrap()
                                                        .gap(px(16.0))
                                                        .items_stretch()
                                                        .child(component(move |cx| {
                                                            action_slide_counter_card(state, cx)
                                                        }))
                                                        .child(component(move |cx| {
                                                            date_reel_card(state, cx)
                                                        })),
                                                ),
                                        )
                                    }
                                })
                                .child_when(is_scene_tab, move || {
                                    component(move |cx| ios_photos_scene(state, insets_sig, cx))
                                })
                                .child_when(is_catalog_tab, {
                                    let pad_left = pad_left.clone();
                                    let pad_right = pad_right.clone();
                                    let theme_transition = theme_transition.clone();
                                    let transition_origin = Rc::clone(&transition_origin);
                                    move || {
                                        div()
                                            .absolute()
                                            .top(bar_top.clone())
                                            .left(pad_left.clone())
                                            .right(pad_right.clone())
                                            .pointer_events(solor::style::PointerEvents::None)
                                            .child(
                                                div()
                                                    .w_full()
                                                    .pointer_events(
                                                        solor::style::PointerEvents::Auto,
                                                    )
                                                    .child(header_bar(
                                                        state,
                                                        theme_transition.clone(),
                                                        Rc::clone(&transition_origin),
                                                    )),
                                            )
                                    }
                                })
                                .child(
                                    div()
                                        .absolute()
                                        .bottom(bar_bottom)
                                        .left(pad_left)
                                        .right(pad_right)
                                        .pointer_events(solor::style::PointerEvents::None)
                                        .child(bottom_nav(state)),
                                )
                                .child(dialog)
                                .child(share_dialog)
                                .child(ToastHost::new(toast_handle)),
                        )
                        .on_hover_position(move |pos, _| {
                            if let Some(pos) = pos
                                && pos.size.width.get() > 0.0
                                && pos.size.height.get() > 0.0
                            {
                                hover_origin.set([
                                    (pos.position.x.get() / pos.size.width.get()).clamp(0.0, 1.0),
                                    (pos.position.y.get() / pos.size.height.get()).clamp(0.0, 1.0),
                                ]);
                            }
                            Ok(())
                        }),
                    ),
                )
            })
        },
    )
}
