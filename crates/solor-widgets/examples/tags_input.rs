//! Interactive studio showcase for [`TagsInput`] and [`TagsInputState`] across wrapping tags,
//! delimiters, validation, autocomplete suggestions, variants, sizes, and dark mode.
use anyhow::Result;
use solor::{
    Fill, Rgba, SharedString, Styled, Ui, component, div, px,
    style::{Background, BorderStyle, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, ControlSize, IconSource, Switch, TagSuggestion, TagsInput, TagsInputOptions,
    TagsInputState, ThemePalette, WidgetThemeRuntime, provide_widget_theme,
};

fn palette_color(
    runtime: WidgetThemeRuntime,
    pick: fn(&ThemePalette) -> Rgba,
    cx: &mut solor::Context<'_>,
) -> solor::Signal<Rgba> {
    cx.derived(move |r| Ok(pick(&r.read(runtime.state_signal())?.theme.palette())))
        .expect("palette color signal")
}

fn format_tags_summary(tags: &[SharedString]) -> SharedString {
    if tags.is_empty() {
        SharedString::from_static("Tags (0): none")
    } else {
        let joined: Vec<&str> = tags.iter().map(|tag| tag.as_ref()).collect();
        SharedString::from(format!("Tags ({}): {}", tags.len(), joined.join(", ")))
    }
}

fn main() -> Result<()> {
    let options = WindowOptions::new("Solor TagsInput Studio").size(px(960.0), px(720.0));

    run_window(
        options,
        Ui::new(),
        component(move |cx| {
            let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
            let dark_mode = cx.signal(false);

            let basic_state = TagsInputState::with_options(
                cx,
                TagsInputOptions::default()
                    .delimiters([',', ';'])
                    .add_on_blur(true),
            );
            let _ = basic_state.set_tags(cx, ["Design", "Rust", "Solor", "UI"]);

            let validated_state = TagsInputState::with_options(
                cx,
                TagsInputOptions::default()
                    .max_tags(5)
                    .delimiters([',', ';']),
            );
            validated_state.set_validator(|tag| {
                if tag.contains('!') || tag.contains(' ') {
                    Err("Spaces and '!' are not allowed".into())
                } else {
                    Ok(())
                }
            });
            let _ = validated_state.set_tags(cx, ["v1.0", "widgets"]);

            let suggestions_state = TagsInputState::new(cx);
            let _ = suggestions_state.set_tags(cx, ["Rust"]);
            let allow_custom = cx.signal(true);

            let pill_state = TagsInputState::new(cx);
            let _ = pill_state.set_tags(cx, ["Pill", "Rounded", "Chips"]);

            let readonly_state = TagsInputState::new(cx);
            let _ = readonly_state.set_tags(cx, ["Read-only", "Locked"]);

            let disabled_state = TagsInputState::new(cx);
            let _ = disabled_state.set_tags(cx, ["Disabled"]);

            let bg_canvas = palette_color(runtime, |p| p.canvas, cx);
            let bg_surface = palette_color(runtime, |p| p.surface, cx);
            let border_edge = palette_color(runtime, |p| p.border, cx);
            let fg_primary = palette_color(runtime, |p| p.foreground, cx);
            let fg_muted = palette_color(runtime, |p| p.foreground_muted, cx);
            let fg_error = palette_color(runtime, |p| p.error, cx);

            let basic_tags = basic_state.tags_signal();
            let validated_tags = validated_state.tags_signal();
            let validated_error_sig = validated_state.error_signal();
            let suggestions_tags = suggestions_state.tags_signal();

            let basic_summary = cx
                .derived(move |r| Ok(format_tags_summary(r.read(basic_tags)?)))
                .expect("basic summary");
            let validated_summary = cx
                .derived(move |r| Ok(format_tags_summary(r.read(validated_tags)?)))
                .expect("validated summary");
            let validated_err = cx
                .derived(move |r| {
                    Ok(match r.read(validated_error_sig)? {
                        Some(err) => SharedString::from(format!("Error: {err}")),
                        None => SharedString::from_static("Valid (up to 5 tags, no spaces or '!')"),
                    })
                })
                .expect("validated err");
            let suggestions_summary = cx
                .derived(move |r| Ok(format_tags_summary(r.read(suggestions_tags)?)))
                .expect("suggestions summary");

            let card = |title: &'static str, subtitle: &'static str| {
                div()
                    .w(px(440.0))
                    .p(px(16.0))
                    .gap(px(10.0))
                    .rounded(px(12.0))
                    .border(px(1.0))
                    .border_style(BorderStyle::Solid)
                    .border_color(Property::from_signal(border_edge, |&c| c))
                    .bg(Property::from_signal(bg_surface, |&c| {
                        Background::Fixed(Fill::Solid(c))
                    }))
                    .flex()
                    .flex_col()
                    .items_stretch()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                text(title)
                                    .text_size(px(15.0))
                                    .font_weight(600)
                                    .text_color(Property::from_signal(fg_primary, |&c| c)),
                            )
                            .child(
                                text(subtitle)
                                    .text_size(px(12.5))
                                    .text_color(Property::from_signal(fg_muted, |&c| c)),
                            ),
                    )
            };

            let suggestions = vec![
                TagSuggestion::label_only("Rust")
                    .group("Languages")
                    .description("Systems & UI implementation"),
                TagSuggestion::label_only("TypeScript")
                    .group("Languages")
                    .description("Web & tooling scripts"),
                TagSuggestion::label_only("Python")
                    .group("Languages")
                    .description("Automation & ML workflows"),
                TagSuggestion::label_only("Theme")
                    .group("Solor")
                    .keywords("tokens style dark")
                    .description("Semantic design tokens"),
                TagSuggestion::label_only("Layout")
                    .group("Solor")
                    .description("Flexbox & virtual lists"),
                TagSuggestion::label_only("Accessibility")
                    .group("Solor")
                    .description("Roles & keyboard focus"),
            ];

            let root = div()
                .w_full()
                .h_full()
                .p(px(24.0))
                .gap(px(18.0))
                .bg(Property::from_signal(bg_canvas, |&c| {
                    Background::Fixed(Fill::Solid(c))
                }))
                .flex()
                .flex_col()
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
                                .gap(px(2.0))
                                .child(
                                    text("TagsInput Studio")
                                        .text_size(px(20.0))
                                        .font_weight(700)
                                        .text_color(Property::from_signal(fg_primary, |&c| c)),
                                )
                                .child(
                                    text("Wrapping chips, delimiter splitting, validation, two-step Backspace, and autocomplete suggestions")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(fg_muted, |&c| c)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    text("Dark Mode")
                                        .text_size(px(13.0))
                                        .text_color(Property::from_signal(fg_primary, |&c| c)),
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
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .gap(px(16.0))
                        .child(
                            card(
                                "Wrapping, Delimiters & Clearable",
                                "Type ',' or ';' or press Enter (also commits on blur)",
                            )
                            .child(
                                TagsInput::new(basic_state)
                                    .full_width(true)
                                    .clearable(true)
                                    .prefix_icon(IconSource::builtin(BuiltinIcon::Search))
                                    .placeholder("Add tags (comma separated)..."),
                            )
                            .child(
                                text(Property::from_signal(basic_summary, |s| s.clone()))
                                    .text_size(px(12.0))
                                    .text_color(Property::from_signal(fg_muted, |&c| c)),
                            ),
                        )
                        .child(
                            card(
                                "Validation & Max Tags (5)",
                                "Rejects duplicates, spaces, and '!' while preserving rejected draft",
                            )
                            .child(
                                TagsInput::new(validated_state)
                                    .full_width(true)
                                    .clearable(true)
                                    .placeholder("Enter valid tag..."),
                            )
                            .child(
                                text(Property::from_signal(validated_err, |s| s.clone()))
                                    .text_size(px(12.0))
                                    .text_color(Property::from_signal(fg_error, |&c| c)),
                            )
                            .child(
                                text(Property::from_signal(validated_summary, |s| s.clone()))
                                    .text_size(px(12.0))
                                    .text_color(Property::from_signal(fg_muted, |&c| c)),
                            ),
                        )
                        .child(
                            card(
                                "Autocomplete Suggestions",
                                "ArrowUp/Down + Enter to pick; already-added tags stay hidden",
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        text("Allow custom tags")
                                            .text_size(px(12.5))
                                            .text_color(Property::from_signal(fg_primary, |&c| c)),
                                    )
                                    .child(Switch::new(allow_custom).size(ControlSize::Sm).on_change(
                                        move |v, cx| cx.set(allow_custom, v),
                                    )),
                            )
                            .child(
                                component(move |cx| {
                                    let custom = *cx.read(allow_custom).unwrap_or(&true);
                                    TagsInput::new(suggestions_state.clone())
                                        .full_width(true)
                                        .clearable(true)
                                        .suggestions(suggestions.clone())
                                        .allow_custom(custom)
                                        .placeholder("Search or pick tags...")
                                }),
                            )
                            .child(
                                text(Property::from_signal(suggestions_summary, |s| s.clone()))
                                    .text_size(px(12.0))
                                    .text_color(Property::from_signal(fg_muted, |&c| c)),
                            ),
                        )
                        .child(
                            card(
                                "Variants, Sizes & States",
                                "Pill chips, filled variant, Sm/Lg sizes, read-only, and disabled",
                            )
                            .child(
                                TagsInput::new(pill_state)
                                    .full_width(true)
                                    .variant("filled")
                                    .pill_tags(true)
                                    .size(ControlSize::Lg)
                                    .placeholder("Filled pill lg..."),
                            )
                            .child(
                                TagsInput::new(readonly_state)
                                    .full_width(true)
                                    .size(ControlSize::Sm)
                                    .read_only(true),
                            )
                            .child(
                                TagsInput::new(disabled_state)
                                    .full_width(true)
                                    .size(ControlSize::Sm)
                                    .disabled(true),
                            ),
                        ),
                );

            provide_widget_theme(runtime, root)
        }),
    )
}
