//! Interactive Feedback & Placeholder Studio showcasing [`Alert`], [`EmptyState`],
//! [`Skeleton`], [`Avatar`], and [`AvatarGroup`].
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, Ui, component, div, px,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Alert, Avatar, AvatarGroup, AvatarShape, AvatarStatus, BuiltinIcon, Button, ControlSize,
    EmptyState, ScrollArea, ScrollAreaAxis, Skeleton, SkeletonAnimation, SkeletonShape, Switch,
    ThemePalette, WidgetThemeRuntime, provide_widget_theme,
};

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn studio_card(
    title: &'static str,
    runtime: WidgetThemeRuntime,
    content: impl solor::IntoElement + 'static,
) -> impl solor::IntoElement {
    component(move |cx| {
        let card_bg = palette_color(runtime, |p| p.surface, cx);
        let card_border = palette_color(runtime, |p| p.border, cx);
        let title_fg = palette_color(runtime, |p| p.foreground, cx);

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .p(px(16.0))
            .rounded(px(10.0))
            .border(px(1.0))
            .border_color(Property::from_signal(card_border, |&c| c))
            .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
            .child(
                text(title)
                    .text_size(px(14.0))
                    .font_weight(600)
                    .text_color(Property::from_signal(title_fg, |&c| c)),
            )
            .child(content)
    })
}

fn main() -> Result<()> {
    let options =
        WindowOptions::new("Solor Feedback & Placeholder Studio").size(px(1020.0), px(820.0));

    run_window(
        options,
        Ui::new(),
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let dark_mode = cx.signal(false);
            let alert_open = cx.signal(true);
            let skeleton_loading = cx.signal(true);

            let root_bg = palette_color(runtime, |p| p.surface_sunken, cx);
            let heading_fg = palette_color(runtime, |p| p.foreground, cx);
            let muted_fg = palette_color(runtime, |p| p.foreground_secondary, cx);

            let body = div()
                .w_full()
                .flex()
                .flex_col()
                .items_stretch()
                .gap(px(16.0))
                .p(px(24.0))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    text("Feedback & Placeholder Essentials")
                                        .text_size(px(22.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(heading_fg, |&c| c)),
                                )
                                .child(
                                    text("Alert banners, Avatar badges & stacks, Skeleton shimmer/pulse placeholders, and EmptyState panels.")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text("Dark mode")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(muted_fg, |&c| c)),
                                )
                                .child(Switch::new(dark_mode).on_change(move |dark, cx| {
                                    cx.set(dark_mode, dark)?;
                                    runtime.set(
                                        cx,
                                        if dark {
                                            NeutralTheme::dark()
                                        } else {
                                            NeutralTheme::light()
                                        },
                                    )
                                })),
                        ),
                )
                .child(studio_card(
                    "Alerts (Info, Success, Warning, Error, Solid & Dismissible)",
                    runtime,
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .gap(px(10.0))
                        .child(
                            Alert::info("Scheduled maintenance window")
                                .description("Cluster upgrades run Sunday 02:00-02:30 UTC with zero expected downtime.")
                                .open(alert_open)
                                .closable(true)
                                .on_close(move |cx| cx.set(alert_open, false))
                                .action(
                                    Button::new("Dismiss").on_press(move |cx| {
                                        cx.set(alert_open, false)
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    Button::new(Property::from_signal(alert_open, |&open| {
                                        SharedString::from(if open {
                                            "Hide Banner"
                                        } else {
                                            "Restore Banner"
                                        })
                                    }))
                                    .on_press(move |cx| cx.update_in_place(alert_open, |v| *v = !*v)),
                                ),
                        )
                        .child(
                            Alert::success("Deployment promoted to production")
                                .description("All 12 edge regions reported healthy probes within 45s."),
                        )
                        .child(
                            Alert::warning("TLS certificate expires in 11 days")
                                .description("Auto-renewal is queued; verify DNS TXT records if propagation stalls.")
                                .action(Button::new("Verify DNS")),
                        )
                        .child(
                            Alert::error("Webhook delivery paused after 5 retries")
                                .description("Endpoint https://hooks.internal/events returned HTTP 503."),
                        )
                        .child(
                            Alert::info("High-contrast announcement")
                                .variant("solid")
                                .description("Solid primary variant for top-level workspace banners."),
                        ),
                ))
                .child(studio_card(
                    "Avatars & AvatarGroup (Sizes, Shapes, Statuses, Variants, Overflow Stack)",
                    runtime,
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(20.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    Avatar::from_name("Ada Lovelace")
                                        .size(ControlSize::Sm)
                                        .variant("primary")
                                        .status(AvatarStatus::Online),
                                )
                                .child(
                                    Avatar::from_name("Grace Hopper")
                                        .size(ControlSize::Md)
                                        .variant("accent")
                                        .status(AvatarStatus::Away),
                                )
                                .child(
                                    Avatar::from_name("Alan Turing")
                                        .size(ControlSize::Lg)
                                        .variant("bordered")
                                        .status(AvatarStatus::Busy),
                                )
                                .child(
                                    Avatar::from_name("张伟")
                                        .shape(AvatarShape::Rounded)
                                        .variant("subtle")
                                        .status(AvatarStatus::Offline),
                                )
                                .child(
                                    Avatar::new()
                                        .icon(BuiltinIcon::Search)
                                        .shape(AvatarShape::Rounded),
                                ),
                        )
                        .child(
                            AvatarGroup::new([
                                Avatar::from_name("Ada Lovelace").variant("primary"),
                                Avatar::from_name("Grace Hopper").variant("accent"),
                                Avatar::from_name("Alan Turing").variant("bordered"),
                                Avatar::from_name("Margaret Hamilton").variant("subtle"),
                                Avatar::from_name("Ken Thompson"),
                                Avatar::from_name("Dennis Ritchie"),
                            ])
                            .max_visible(4)
                            .size(ControlSize::Md),
                        ),
                ))
                .child(studio_card(
                    "Skeleton Placeholders (Shimmer, Pulse, Text Stack & Live Loading Toggle)",
                    runtime,
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    Button::new(Property::from_signal(skeleton_loading, |&l| {
                                        SharedString::from(if l {
                                            "Finish Loading"
                                        } else {
                                            "Replay Skeleton"
                                        })
                                    }))
                                    .on_press(move |cx| {
                                        cx.update_in_place(skeleton_loading, |v| *v = !*v)
                                    }),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(14.0))
                                .child(Skeleton::circle(px(44.0)).loading(skeleton_loading))
                                .child(
                                    div().flex_1().min_w(px(0.0)).child(
                                        Skeleton::text(3)
                                            .last_line_width(0.55)
                                            .loading(skeleton_loading)
                                            .child(
                                                Alert::success("Telemetry snapshot loaded")
                                                    .description("Latency p95: 38ms across 248 healthy services."),
                                            ),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(
                                    Skeleton::rect(px(180.0), px(28.0))
                                        .shape(SkeletonShape::Pill)
                                        .animation(SkeletonAnimation::Shimmer),
                                )
                                .child(
                                    Skeleton::rect(px(220.0), px(28.0))
                                        .animation(SkeletonAnimation::Pulse)
                                        .variant("subtle"),
                                ),
                        ),
                ))
                .child(studio_card(
                    "EmptyState Variants (default, card, dashed)",
                    runtime,
                    div()
                        .w_full()
                        .flex()
                        .flex_row()
                        .gap(px(12.0))
                        .child(
                            div().flex_1().min_w(px(0.0)).child(
                                EmptyState::new("No matching clusters")
                                    .description("Try broadening your search keywords or clearing filters.")
                                    .icon(BuiltinIcon::Search)
                                    .variant("card")
                                    .action(Button::new("Clear filters")),
                            ),
                        )
                        .child(
                            div().flex_1().min_w(px(0.0)).child(
                                EmptyState::new("Drop pipeline config here")
                                    .description("Upload a YAML manifest or start from a template.")
                                    .icon(BuiltinIcon::Plus)
                                    .variant("dashed")
                                    .action(Button::new("New manifest").variant("primary")),
                            ),
                        ),
                ));

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(root_bg, |&c| Background::from(c)))
                    .child(
                        ScrollArea::new(body)
                            .axis(ScrollAreaAxis::Vertical)
                            .w_full()
                            .h_full(),
                    ),
            )
        }),
    )
}
