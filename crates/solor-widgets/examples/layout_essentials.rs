//! Interactive Layout Essentials Studio showcasing Breadcrumb, Tag, and Divider.
use anyhow::Result;
use solor::{
    Rgba, SharedString, Styled, component, div, px,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Breadcrumb, BreadcrumbItem, BreadcrumbSeparator, BuiltinIcon, Button, ControlSize, Divider,
    DividerLabelAlign, ScrollArea, Tag, ThemePalette, WidgetThemeRuntime, provide_widget_theme,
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

fn sample_path() -> Vec<BreadcrumbItem> {
    vec![
        BreadcrumbItem::new("root", "solor-ui").icon(BuiltinIcon::Search),
        BreadcrumbItem::new("crates", "crates"),
        BreadcrumbItem::new("widgets", "solor-widgets"),
        BreadcrumbItem::new("src", "src"),
        BreadcrumbItem::new("components", "components"),
        BreadcrumbItem::new("breadcrumb", "breadcrumb.rs"),
    ]
}

fn main() -> Result<()> {
    let ui = solor::Ui::new();
    run_window(
        WindowOptions::new("Solor Layout Essentials Studio").size(px(860.0), px(680.0)),
        ui,
        component(|cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let studio = cx.signal(StudioState::default());

            let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
            let surface_bg = palette_color(runtime, |p| p.surface, cx);
            let border_col = palette_color(runtime, |p| p.border, cx);
            let fg_col = palette_color(runtime, |p| p.foreground, cx);
            let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

            let is_disabled = Property::from_signal(studio, |s| s.disabled);
            let path_items = cx.signal(sample_path());
            let nav_status = cx.signal(SharedString::from("Click any breadcrumb segment"));

            let filter_rust = cx.signal(true);
            let filter_gui = cx.signal(false);
            let filter_a11y = cx.signal(true);

            let show_tag_alpha = cx.signal(true);
            let show_tag_beta = cx.signal(true);

            let body = div()
            .flex()
            .flex_col()
            .items_stretch()
            .p(px(24.0))
            .gap(px(18.0))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                text("Layout Essentials Studio")
                                    .text_size(px(22.0))
                                    .font_weight(600),
                            )
                            .child(
                                text("Breadcrumb trails with overflow menus, semantic & selectable Tags, and horizontal/vertical Dividers.")
                                    .text_size(px(13.0))
                                    .text_color(Property::from_signal(muted_col, |&c| c)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .gap(px(8.0))
                            .child(Button::new("Toggle Disable").on_press(move |cx| {
                                cx.update_in_place(studio, |s| s.disabled = !s.disabled)
                            }))
                            .child(Button::new("Theme").on_press(move |cx| {
                                let dark = !cx.read(studio)?.dark;
                                cx.update_in_place(studio, |s| s.dark = dark)?;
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
            .child(
                card(
                    "Breadcrumb Navigation",
                    "Standard chevron trail plus max_items(4) collapsed trail opening an overflow DropdownMenu.",
                    surface_bg,
                    border_col,
                    muted_col,
                )
                .child(
                    Breadcrumb::new(path_items)
                        .disabled(is_disabled.clone())
                        .on_navigate(move |id, cx| {
                            cx.set(nav_status, SharedString::from(format!("Navigated to: {id}")))
                        }),
                )
                .child(
                    Breadcrumb::new(path_items)
                        .separator(BreadcrumbSeparator::Slash)
                        .max_items(4)
                        .disabled(is_disabled.clone())
                        .on_navigate(move |id, cx| {
                            cx.set(
                                nav_status,
                                SharedString::from(format!("Navigated (collapsed) to: {id}")),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(
                            text(Property::from_signal(nav_status, Clone::clone))
                                .text_size(px(12.5))
                                .text_color(Property::from_signal(muted_col, |&c| c)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(8.0))
                                .child(Button::new("Truncate Path").on_press(move |cx| {
                                    cx.update_in_place(path_items, |list| {
                                        if list.len() > 2 {
                                            list.pop();
                                        }
                                    })
                                }))
                                .child(Button::new("Reset Path").on_press(move |cx| {
                                    cx.update_in_place(path_items, |list| *list = sample_path())
                                })),
                        ),
                ),
            )
            .child(
                card(
                    "Tags",
                    "8 semantic variants, selectable filter chips, closable chips, pill shapes, and Sm / Md / Lg sizes.",
                    surface_bg,
                    border_col,
                    muted_col,
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(8.0))
                        .child(Tag::new("Neutral").variant("neutral"))
                        .child(Tag::new("Outline").variant("outline"))
                        .child(Tag::new("Primary").variant("primary"))
                        .child(Tag::new("Accent").variant("accent"))
                        .child(
                            Tag::new("Success")
                                .variant("success")
                                .icon(BuiltinIcon::CircleCheck)
                                .pill(true),
                        )
                        .child(
                            Tag::new("Warning")
                                .variant("warning")
                                .icon(BuiltinIcon::CircleAlert)
                                .pill(true),
                        )
                        .child(
                            Tag::new("Error")
                                .variant("error")
                                .icon(BuiltinIcon::CircleX)
                                .pill(true),
                        )
                        .child(
                            Tag::new("Info")
                                .variant("info")
                                .icon(BuiltinIcon::Info)
                                .pill(true),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            Tag::new("Rust")
                                .selected(filter_rust)
                                .disabled(is_disabled.clone())
                                .on_select_change(move |v, cx| cx.set(filter_rust, v)),
                        )
                        .child(
                            Tag::new("GUI")
                                .selected(filter_gui)
                                .disabled(is_disabled.clone())
                                .on_select_change(move |v, cx| cx.set(filter_gui, v)),
                        )
                        .child(
                            Tag::new("Accessibility")
                                .selected(filter_a11y)
                                .disabled(is_disabled.clone())
                                .on_select_change(move |v, cx| cx.set(filter_a11y, v)),
                        )
                        .child(
                            div()
                                .visible_when(show_tag_alpha)
                                .child(
                                    Tag::new("alpha-channel")
                                        .variant("primary")
                                        .size(ControlSize::Sm)
                                        .disabled(is_disabled.clone())
                                        .on_close(move |cx| cx.set(show_tag_alpha, false)),
                                ),
                        )
                        .child(
                            div()
                                .visible_when(show_tag_beta)
                                .child(
                                    Tag::new("beta-feature")
                                        .variant("accent")
                                        .size(ControlSize::Lg)
                                        .disabled(is_disabled)
                                        .on_close(move |cx| cx.set(show_tag_beta, false)),
                                ),
                        )
                        .child(Button::new("Restore Tags").on_press(move |cx| {
                            cx.set(show_tag_alpha, true)?;
                            cx.set(show_tag_beta, true)
                        })),
                ),
            )
            .child(
                card(
                    "Dividers",
                    "Solid, strong, dashed, dotted, aligned horizontal labels, and vertical inline toolbar separators.",
                    surface_bg,
                    border_col,
                    muted_col,
                )
                .child(Divider::horizontal())
                .child(
                    Divider::horizontal()
                        .label("Start Aligned")
                        .label_align(DividerLabelAlign::Start)
                        .variant("strong"),
                )
                .child(
                    Divider::horizontal()
                        .label("Centered Dashed")
                        .label_align(DividerLabelAlign::Center)
                        .variant("dashed"),
                )
                .child(
                    Divider::horizontal()
                        .label("End Dotted")
                        .label_align(DividerLabelAlign::End)
                        .variant("dotted"),
                )
                .child(
                    div()
                        .h(px(28.0))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(12.0))
                        .child(text("Cut").text_size(px(13.0)))
                        .child(Divider::vertical())
                        .child(text("Copy").text_size(px(13.0)))
                        .child(Divider::vertical().variant("dashed"))
                        .child(text("Paste").text_size(px(13.0))),
                ),
            );

            provide_widget_theme(
                runtime,
                div()
                    .w_full()
                    .h_full()
                    .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
                    .text_color(Property::from_signal(fg_col, |&c| c))
                    .child(ScrollArea::new(body).w_full().h_full()),
            )
        }),
    )
}
