//! Interactive Button Studio demonstrating variants, parts, scopes, fills, borders, and sizes.
use anyhow::Result;
use solor::{
    Fill, IntoElement, Length, Rgba, SharedString, Styled, SvgAsset, color_stop, component, div,
    linear_gradient, px, rgb,
    style::{Background, BorderStyle, Corners, Property},
    text,
};
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    Button, ButtonState, ButtonStyle, ControlSize, ModeValues, ResolveContext, StyleSet, Theme,
    ThemeRuntime, ThemeScope, ThemeStore, Token, TokenDefinition, color_with_alpha, default_theme,
    provide_scope, provide_theme,
};

const SPARKLE_SVG: &[u8] = br#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 3l1.9 5.6L19.5 10.5l-5.6 1.9L12 18l-1.9-5.6L4.5 10.5l5.6-1.9z"/></svg>"#;
const ARROW_SVG: &[u8] = br#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12h14M13 5l7 7-7 7"/></svg>"#;
const TRASH_SVG: &[u8] = br#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 6h18M8 6V4h8v2M6 6l1 14h10l1-14"/></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq)]
enum FillChoice {
    Theme,
    Solid,
    Gradient,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BorderChoice {
    Theme,
    Solid,
    Dashed,
    Dotted,
    Gradient,
    Flow,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PaletteChoice {
    Azure,
    Jade,
    Violet,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct StudioConfig {
    fill: FillChoice,
    border: BorderChoice,
    pill: bool,
    size: ControlSize,
    palette: PaletteChoice,
}

impl Default for StudioConfig {
    fn default() -> Self {
        Self {
            fill: FillChoice::Theme,
            border: BorderChoice::Theme,
            pill: false,
            size: ControlSize::Md,
            palette: PaletteChoice::Azure,
        }
    }
}

fn studio_theme() -> Theme {
    let mut theme = default_theme();
    let neutral = theme
        .style_sets
        .get_mut("neutral")
        .expect("default theme includes neutral");

    for (name, light, dark) in [
        ("azure_start", 0x1677ff, 0x3b82f6),
        ("azure_end", 0x06b6d4, 0x22d3ee),
        ("jade_start", 0x059669, 0x10b981),
        ("jade_end", 0x14b8a6, 0x2dd4bf),
        ("violet_start", 0x7c3aed, 0x8b5cf6),
        ("violet_end", 0xec4899, 0xf472b6),
    ] {
        neutral.tokens.insert(
            name.into(),
            TokenDefinition::Color(ModeValues::constant(rgb(light)).mode("dark", rgb(dark))),
        );
    }

    let compact = StyleSet::new()
        .extends("neutral")
        .length("control_height", ModeValues::constant(px(30.0)))
        .length("spacing_inline", ModeValues::constant(px(12.0)))
        .length("radius_control", ModeValues::constant(px(6.0)));
    theme.style_sets.insert("compact".into(), compact);
    theme
}

fn palette_colors(palette: PaletteChoice, dark: bool) -> (Rgba, Rgba) {
    match (palette, dark) {
        (PaletteChoice::Azure, false) => (rgb(0x1677ff), rgb(0x06b6d4)),
        (PaletteChoice::Azure, true) => (rgb(0x3b82f6), rgb(0x22d3ee)),
        (PaletteChoice::Jade, false) => (rgb(0x059669), rgb(0x14b8a6)),
        (PaletteChoice::Jade, true) => (rgb(0x10b981), rgb(0x2dd4bf)),
        (PaletteChoice::Violet, false) => (rgb(0x7c3aed), rgb(0xec4899)),
        (PaletteChoice::Violet, true) => (rgb(0x8b5cf6), rgb(0xf472b6)),
    }
}

fn apply_studio_style(
    style: &mut ButtonStyle,
    state: ButtonState,
    config: StudioConfig,
    dark: bool,
    primary: bool,
) {
    let (start, end) = palette_colors(config.palette, dark);
    let on_primary = rgb(0xffffff);
    let radius = if config.pill {
        px(999.0)
    } else {
        match config.size {
            ControlSize::Sm => px(6.0),
            ControlSize::Md => px(8.0),
            ControlSize::Lg => px(12.0),
        }
    };
    let (height, pad_x, text_size) = match config.size {
        ControlSize::Sm => (px(30.0), px(12.0), px(12.5)),
        ControlSize::Md => (px(36.0), px(18.0), px(14.0)),
        ControlSize::Lg => (px(44.0), px(24.0), px(15.5)),
    };

    style.height = Length::from(height);
    style.padding.left = pad_x;
    style.padding.right = pad_x;
    style.label_size = text_size;
    style.radius = Corners::all(radius);

    match config.fill {
        FillChoice::Theme if primary => {
            style.bg = Fill::Solid(if state.hovered {
                color_with_alpha(start, 0.88)
            } else {
                start
            });
            style.label_color = on_primary;
            style.icon_color = on_primary;
            style.border_fill = Fill::Solid(Rgba::new(0, 0, 0, 0));
        }
        FillChoice::Theme => {}
        FillChoice::Solid => {
            style.bg = Fill::Solid(start);
            style.border_fill = Fill::Solid(Rgba::new(0, 0, 0, 0));
            style.label_color = on_primary;
            style.icon_color = on_primary;
        }
        FillChoice::Gradient => {
            if let Ok(grad) = linear_gradient(125.0, [color_stop(start, 0.0), color_stop(end, 1.0)])
            {
                style.bg = Fill::Gradient(grad);
            }
            style.border_fill = Fill::Solid(Rgba::new(0, 0, 0, 0));
            style.label_color = on_primary;
            style.icon_color = on_primary;
        }
    }

    match config.border {
        BorderChoice::Theme => {}
        BorderChoice::Solid => {
            style.border_width = px(1.5);
            style.border_style = BorderStyle::Solid;
            style.border_fill = Fill::Solid(start);
        }
        BorderChoice::Dashed => {
            style.border_width = px(1.5);
            style.border_style = BorderStyle::Dashed;
            style.border_fill = Fill::Solid(start);
        }
        BorderChoice::Dotted => {
            style.border_width = px(1.5);
            style.border_style = BorderStyle::Dotted;
            style.border_fill = Fill::Solid(start);
        }
        BorderChoice::Gradient | BorderChoice::Flow => {
            style.border_width = px(2.0);
            style.border_style = BorderStyle::Solid;
            if let Ok(grad) = linear_gradient(
                45.0,
                [
                    color_stop(start, 0.0),
                    color_stop(end, 0.5),
                    color_stop(start, 1.0),
                ],
            ) {
                style.border_fill = Fill::Gradient(grad);
            }
        }
    }
}

fn token_color_signal(
    cx: &mut solor::Context<'_>,
    runtime: ThemeRuntime,
    token: &'static str,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| {
        let s = r.read(runtime.state_signal())?;
        let ctx = ResolveContext::new(s.store.theme(), s.store.mode(), &s.style_set)?;
        Ok(ctx.resolve(&Token::<Rgba>::new(token).into())?)
    })
    .expect("derived theme token color")
}

fn section_row(
    label: &'static str,
    muted_col: solor::Signal<Rgba>,
    items: Vec<solor::AnyElement>,
) -> solor::Div {
    let mut row = div()
        .w_full()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(8.0))
        .child(
            div().w(px(74.0)).flex_shrink(0.0).child(
                text(label)
                    .whitespace_nowrap()
                    .text_size(px(12.5))
                    .font_weight(600)
                    .text_color(Property::from_signal(muted_col, |&c| c)),
            ),
        );
    for item in items {
        row = row.child(item);
    }
    row
}

fn main() -> Result<()> {
    let sparkle = SvgAsset::from_bytes(SPARKLE_SVG)?;
    let arrow = SvgAsset::from_bytes(ARROW_SVG)?;
    let trash = SvgAsset::from_bytes(TRASH_SVG)?;

    let root = component(move |cx| {
        let store = ThemeStore::new(studio_theme(), "light").expect("valid studio theme");
        let runtime = ThemeRuntime::new(cx, store, "neutral").expect("valid studio runtime");

        let config = cx.signal(StudioConfig::default());
        let disabled = cx.signal(false);
        let dark_mode = cx.signal(false);
        let compact_set = cx.signal(false);
        let activations = cx.signal(0_usize);

        let canvas_bg = token_color_signal(cx, runtime, "canvas");
        let card_bg = token_color_signal(cx, runtime, "surface_sunken");
        let surface_bg = token_color_signal(cx, runtime, "surface");
        let border_col = token_color_signal(cx, runtime, "edge_subtle");
        let fg_col = token_color_signal(cx, runtime, "foreground");
        let muted_col = token_color_signal(cx, runtime, "foreground_muted");

        let activation_label = Property::from_signal(activations, |count| {
            SharedString::from(format!("Activations: {count}"))
        });

        let cfg_choice = |label: &'static str,
                          pred: fn(&StudioConfig) -> bool,
                          mut_fn: fn(&mut StudioConfig)| {
            Button::new(label)
                .size(ControlSize::Sm)
                .selected(Property::from_signal(config, pred))
                .on_press(move |cx| cx.update_in_place(config, mut_fn))
                .into_element()
        };

        let controls_panel = div()
            .w_full()
            .p(px(16.0))
            .rounded(px(12.0))
            .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
            .border(px(1.0))
            .border_color(Property::from_signal(border_col, |&c| c))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(section_row(
                "Theme",
                muted_col,
                vec![
                    Button::new("Dark Mode")
                        .size(ControlSize::Sm)
                        .selected(dark_mode)
                        .on_press(move |cx| {
                            runtime.toggle_mode(cx)?;
                            let next = runtime.mode(cx)? == "dark";
                            cx.set(dark_mode, next)
                        })
                        .into_element(),
                    Button::new("Compact Set")
                        .size(ControlSize::Sm)
                        .selected(compact_set)
                        .on_press(move |cx| {
                            let next = !*cx.read(compact_set)?;
                            runtime.set_style_set(cx, if next { "compact" } else { "neutral" })?;
                            cx.set(compact_set, next)
                        })
                        .into_element(),
                    Button::new("Disabled")
                        .size(ControlSize::Sm)
                        .selected(disabled)
                        .on_press(move |cx| {
                            let next = !*cx.read(disabled)?;
                            cx.set(disabled, next)
                        })
                        .into_element(),
                ],
            ))
            .child(section_row(
                "Fill",
                muted_col,
                vec![
                    cfg_choice(
                        "Theme",
                        |c| c.fill == FillChoice::Theme,
                        |c| c.fill = FillChoice::Theme,
                    ),
                    cfg_choice(
                        "Solid",
                        |c| c.fill == FillChoice::Solid,
                        |c| c.fill = FillChoice::Solid,
                    ),
                    cfg_choice(
                        "Gradient",
                        |c| c.fill == FillChoice::Gradient,
                        |c| c.fill = FillChoice::Gradient,
                    ),
                ],
            ))
            .child(section_row(
                "Border",
                muted_col,
                vec![
                    cfg_choice(
                        "Theme",
                        |c| c.border == BorderChoice::Theme,
                        |c| c.border = BorderChoice::Theme,
                    ),
                    cfg_choice(
                        "Solid",
                        |c| c.border == BorderChoice::Solid,
                        |c| c.border = BorderChoice::Solid,
                    ),
                    cfg_choice(
                        "Dashed",
                        |c| c.border == BorderChoice::Dashed,
                        |c| c.border = BorderChoice::Dashed,
                    ),
                    cfg_choice(
                        "Dotted",
                        |c| c.border == BorderChoice::Dotted,
                        |c| c.border = BorderChoice::Dotted,
                    ),
                    cfg_choice(
                        "Gradient",
                        |c| c.border == BorderChoice::Gradient,
                        |c| c.border = BorderChoice::Gradient,
                    ),
                    cfg_choice(
                        "Flow",
                        |c| c.border == BorderChoice::Flow,
                        |c| c.border = BorderChoice::Flow,
                    ),
                ],
            ))
            .child(section_row(
                "Palette",
                muted_col,
                vec![
                    cfg_choice(
                        "Azure",
                        |c| c.palette == PaletteChoice::Azure,
                        |c| c.palette = PaletteChoice::Azure,
                    ),
                    cfg_choice(
                        "Jade",
                        |c| c.palette == PaletteChoice::Jade,
                        |c| c.palette = PaletteChoice::Jade,
                    ),
                    cfg_choice(
                        "Violet",
                        |c| c.palette == PaletteChoice::Violet,
                        |c| c.palette = PaletteChoice::Violet,
                    ),
                ],
            ))
            .child(section_row(
                "Geometry",
                muted_col,
                vec![
                    cfg_choice("Pill", |c| c.pill, |c| c.pill = !c.pill),
                    cfg_choice(
                        "Sm",
                        |c| c.size == ControlSize::Sm,
                        |c| c.size = ControlSize::Sm,
                    ),
                    cfg_choice(
                        "Md",
                        |c| c.size == ControlSize::Md,
                        |c| c.size = ControlSize::Md,
                    ),
                    cfg_choice(
                        "Lg",
                        |c| c.size == ControlSize::Lg,
                        |c| c.size = ControlSize::Lg,
                    ),
                ],
            ));

        let stage = div()
            .w_full()
            .min_h(px(110.0))
            .p(px(24.0))
            .rounded(px(14.0))
            .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
            .border(px(1.0))
            .border_color(Property::from_signal(border_col, |&c| c))
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(18.0))
            .child(
                Button::new("Primary Action")
                    .variant("primary")
                    .icon(sparkle.clone())
                    .disabled(disabled)
                    .style_with_cx(move |s, st, r| {
                        apply_studio_style(s, st, *r.read(config)?, *r.read(dark_mode)?, true);
                        Ok(())
                    })
                    .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
            )
            .child(
                Button::new("Secondary Action")
                    .icon(arrow.clone())
                    .disabled(disabled)
                    .style_with_cx(move |s, st, r| {
                        apply_studio_style(s, st, *r.read(config)?, *r.read(dark_mode)?, false);
                        Ok(())
                    })
                    .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
            );

        let variants_card = div()
            .w_full()
            .p(px(16.0))
            .rounded(px(12.0))
            .bg(Property::from_signal(card_bg, |&c| Background::from(c)))
            .border(px(1.0))
            .border_color(Property::from_signal(border_col, |&c| c))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                text("Built-in Recipe Variants & Customization")
                    .text_size(px(14.0))
                    .font_weight(600),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        Button::new("Secondary")
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Primary")
                            .variant("primary")
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Dashed")
                            .variant("dashed")
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Text")
                            .variant("text")
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Link")
                            .variant("link")
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Delete")
                            .variant("destructive")
                            .icon(trash)
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        Button::new("Small")
                            .size(ControlSize::Sm)
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Medium")
                            .size(ControlSize::Md)
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Large")
                            .size(ControlSize::Lg)
                            .disabled(disabled)
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(
                        Button::new("Custom Style")
                            .variant("primary")
                            .icon(sparkle)
                            .rounded(px(999.0))
                            .style_with(|s, _| {
                                s.label_weight = 700;
                                s.label_size = px(15.0);
                                s.icon_size = px(18.0);
                                s.icon_color = rgb(0xfef08a);
                            })
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )
                    .child(provide_scope(
                        ThemeScope::new()
                            .color("primary", rgb(0x0d9488))
                            .color("primary_hover", rgb(0x14b8a6))
                            .color("primary_pressed", rgb(0x0f766e)),
                        Button::new("Scoped Primary")
                            .variant("primary")
                            .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
                    )),
            )
            .child(
                Button::new("Full Width Action")
                    .variant("primary")
                    .full_width(true)
                    .disabled(disabled)
                    .on_press(move |cx| cx.update_in_place(activations, |n| *n += 1)),
            );

        let content = div()
            .w_full()
            .flex_shrink(0.0)
            .p(px(24.0))
            .flex()
            .flex_col()
            .items_stretch()
            .gap(px(18.0))
            .child(
                div()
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
                            .gap(px(4.0))
                            .child(
                                text("Solor Widgets · Button Studio")
                                    .text_size(px(22.0))
                                    .font_weight(600),
                            )
                            .child(
                                text("Neutral Plain defaults with composable StylePatch, Parts, Scopes, and Theme Sets.")
                                    .text_size(px(13.0))
                                    .text_color(Property::from_signal(muted_col, |&c| c)),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink(0.0)
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(999.0))
                            .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
                            .border(px(1.0))
                            .border_color(Property::from_signal(border_col, |&c| c))
                            .child(
                                text(activation_label)
                                    .whitespace_nowrap()
                                    .text_size(px(12.5))
                                    .font_weight(600),
                            ),
                    ),
            )
            .child(stage)
            .child(controls_panel)
            .child(variants_card);

        let page = div()
            .w_full()
            .h_full()
            .flex()
            .flex_col()
            .items_stretch()
            .overflow_y_scroll()
            .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
            .text_color(Property::from_signal(fg_col, |&c| c))
            .child(content);

        provide_theme(runtime, page)
    });

    run_window(
        WindowOptions::new("Solor Widgets · Button Studio")
            .app_id("dev.solor.widgets.buttons")
            .size(px(960.0), px(720.0)),
        solor::Ui::new(),
        root,
    )
}
