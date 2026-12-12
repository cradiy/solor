//! Interactive Navigation & View Switching Studio showcasing Segmented and Tabs.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div, px,
    style::{Background, Property},
    text,
    text::TextInputState,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, ControlSize, Segment, Segmented, Tab, Tabs, TextInput, ThemePalette,
    WidgetThemeRuntime, provide_widget_theme,
};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    disabled: bool,
}

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn card(
    title: &'static str,
    subtitle: &'static str,
    surface_bg: solor::Signal<Rgba>,
    border_col: solor::Signal<Rgba>,
    muted_col: solor::Signal<Rgba>,
) -> solor::Div {
    div()
        .flex()
        .flex_col()
        .items_stretch()
        .p(px(18.0))
        .gap(px(14.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_color(Property::from_signal(border_col, |&c| c))
        .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
        .child(
            div()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(2.0))
                .child(text(title).text_size(px(15.0)).font_weight(600))
                .child(
                    text(subtitle)
                        .text_size(px(12.5))
                        .text_color(Property::from_signal(muted_col, |&c| c)),
                ),
        )
}

fn main() -> Result<()> {
    let root = component(|cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        let studio = cx.signal(StudioState::default());

        let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
        let surface_bg = palette_color(runtime, |p| p.surface, cx);
        let border_col = palette_color(runtime, |p| p.border, cx);
        let fg_col = palette_color(runtime, |p| p.foreground, cx);
        let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

        let timeframe = cx.signal(SharedString::from("week"));
        let view_mode = cx.signal(SharedString::from("inspect"));
        let active_tab = cx.signal(SharedString::from("overview"));
        let manual_tab = cx.signal(SharedString::from("first"));
        let draft_input = cx.signal(TextInputState::new("Preserved across tab switches"));

        let is_disabled = Property::from_signal(studio, |s| s.disabled);

        let timeframe_readout = cx
            .derived(move |r| {
                let value = r.read(timeframe)?.clone();
                Ok(SharedString::from(format!("Selected timeframe: {value}")))
            })
            .expect("timeframe readout");

        let manual_readout = cx
            .derived(move |r| {
                let value = r.read(manual_tab)?.clone();
                Ok(SharedString::from(format!("Manual active tab: {value}")))
            })
            .expect("manual readout");

        let header = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(3.0))
                    .child(
                        text("Solor Widgets · Segmented & Tabs Studio")
                            .text_size(px(22.0))
                            .font_weight(700),
                    )
                    .child(
                        text("Equal-width sliding Segmented controls and WAI-ARIA Tabs with retained panels.")
                            .text_size(px(13.0))
                            .text_color(Property::from_signal(muted_col, |&c| c)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_shrink(0.0)
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        Button::new("Dark Mode")
                            .size(ControlSize::Sm)
                            .selected(Property::from_signal(studio, |s| s.dark))
                            .on_press(move |cx| {
                                let next = !cx.read(studio)?.dark;
                                cx.update_in_place(studio, |s| s.dark = next)?;
                                runtime.set(
                                    cx,
                                    if next {
                                        NeutralTheme::dark()
                                    } else {
                                        NeutralTheme::light()
                                    },
                                )
                            }),
                    )
                    .child(
                        Button::new("Disabled")
                            .size(ControlSize::Sm)
                            .selected(Property::from_signal(studio, |s| s.disabled))
                            .on_press(move |cx| {
                                cx.update_in_place(studio, |s| s.disabled = !s.disabled)
                            }),
                    ),
            );

        let segmented_card = card(
            "Segmented",
            "Animated sliding pill, icon/icon-only segments, disabled options, sizes, full_width.",
            surface_bg,
            border_col,
            muted_col,
        )
        .flex_1()
        .min_w(px(0.0))
        .child(text(timeframe_readout).text_size(px(12.5)))
        .child(
            Segmented::new(
                [
                    Segment::new("day", "Day"),
                    Segment::new("week", "Week"),
                    Segment::new("month", "Month"),
                    Segment::new("archive", "Archive").disabled(true),
                ],
                timeframe,
            )
            .full_width(true)
            .accessible_label("Timeframe filter")
            .disabled(is_disabled.clone())
            .on_change(move |value, cx| cx.set(timeframe, value)),
        )
        .child(
            Segmented::new(
                [
                    Segment::new("inspect", "Inspect").icon(BuiltinIcon::Search),
                    Segment::new("approve", "Approve").icon(BuiltinIcon::Check),
                    Segment::new("clear", "Reset").icon_only(BuiltinIcon::Clear),
                ],
                view_mode,
            )
            .size(ControlSize::Lg)
            .accessible_label("View mode")
            .disabled(is_disabled.clone())
            .on_change(move |value, cx| cx.set(view_mode, value)),
        )
        .child(
            Segmented::new(
                [
                    Segment::new("s", "Small"),
                    Segment::new("m", "Medium"),
                    Segment::new("l", "Large"),
                ],
                "m",
            )
            .size(ControlSize::Sm)
            .disabled(is_disabled),
        );

        let tabs_card = card(
            "Tabs & Retained Panels",
            "Automatic activation with state-preserving panels, icons, and manual-activation mode.",
            surface_bg,
            border_col,
            muted_col,
        )
        .flex_1()
        .min_w(px(0.0))
        .child(
            Tabs::new(
                [
                    Tab::new("overview", "Overview")
                        .icon(BuiltinIcon::Check)
                        .panel(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    text("Edit the field below, switch to Details, then switch back — input state stays mounted:")
                                        .text_size(px(12.5)),
                                )
                                .child(TextInput::new(draft_input).placeholder("Type here...")),
                        ),
                    Tab::new("details", "Details")
                        .icon(BuiltinIcon::Search)
                        .panel(
                            text("Retained panel 2: hidden panels use Display::None while staying mounted in the node tree.")
                                .text_size(px(13.0)),
                        ),
                    Tab::new("locked", "Locked")
                        .disabled(true)
                        .panel(text("Unavailable")),
                ],
                active_tab,
            )
            .accessible_label("Workspace sections")
            .on_change(move |value, cx| cx.set(active_tab, value)),
        )
        .child(text(manual_readout).text_size(px(12.5)))
        .child(
            Tabs::new(
                [
                    Tab::new("first", "First (Arrow moves focus)"),
                    Tab::new("second", "Second (Space/Enter activates)"),
                    Tab::new("third", "Third"),
                ],
                manual_tab,
            )
            .size(ControlSize::Sm)
            .manual_activation(true)
            .accessible_label("Manual activation tabs")
            .on_change(move |value, cx| cx.set(manual_tab, value)),
        );

        let page = div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .items_stretch()
            .overflow_y_scroll()
            .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
            .text_color(Property::from_signal(fg_col, |&c| c))
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .p(px(24.0))
                    .gap(px(16.0))
                    .child(header)
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .gap(px(16.0))
                            .child(segmented_card)
                            .child(tabs_card),
                    ),
            );

        provide_widget_theme(runtime, page)
    });

    run_window(
        WindowOptions::new("Solor Widgets · Segmented & Tabs Studio")
            .app_id("dev.solor.widgets.navigation")
            .size(px(1120.0), px(620.0)),
        solor::Ui::new(),
        root,
    )
}
