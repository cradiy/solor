//! Interactive Input & TextArea Studio showcasing TextInput, Password, Validation, and Resizable TextArea.
use anyhow::Result;
use solor::{
    IntoElement, Rgba, SharedString, Styled, component, div, px, rgb, rgba,
    style::{Background, Property},
    text,
    text::TextInputState,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, ControlSize, FocusRingStyle, IconSource, TextArea, TextAreaResize,
    TextInput, ThemePalette, WidgetThemeRuntime, provide_widget_theme,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    size: ControlSize,
    disabled: bool,
    read_only: bool,
}

impl Default for StudioState {
    fn default() -> Self {
        Self {
            dark: false,
            size: ControlSize::Md,
            disabled: false,
            read_only: false,
        }
    }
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
        .gap(px(12.0))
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

fn labeled_field(
    label: &'static str,
    muted_col: solor::Signal<Rgba>,
    field: impl IntoElement,
) -> solor::Div {
    div()
        .w_full()
        .flex()
        .flex_col()
        .items_stretch()
        .gap(px(6.0))
        .child(
            text(label)
                .text_size(px(12.5))
                .font_weight(500)
                .text_color(Property::from_signal(muted_col, |&c| c)),
        )
        .child(field)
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
        let error_col = palette_color(runtime, |p| p.error, cx);

        let name_state = cx.signal(TextInputState::new("Ada Lovelace"));
        let search_state = cx.signal(TextInputState::new(""));
        let limited_state = cx.signal(TextInputState::new("Release 1.0"));
        let email_state = cx.signal(TextInputState::new("invalid-email"));
        let password_state = cx.signal(TextInputState::new("hunter2-secret"));
        let notes_state = cx.signal(TextInputState::new(
            "Drag the bottom-right grip handle vertically.\nArrowUp / ArrowDown moves across visual lines.\nScrollable with visible scrollbar thumb.\nLine 4: press Enter on the last line to auto-scroll.\nLine 5: mouse wheel stays where you scroll.\nCtrl+Enter submits this text area.",
        ));
        let both_resize_state = cx.signal(TextInputState::new(
            "Drag bottom-right corner along BOTH X and Y axes!\nClamped strictly between 180x88 and 520x260.",
        ));
        let fixed_notes_state = cx.signal(TextInputState::new(
            "Resize handle hidden (`TextAreaResize::Disabled`).",
        ));
        let themed_state = cx.signal(TextInputState::new("Custom Caret + Amber Scope"));

        let last_event = cx.signal(SharedString::from_static("Last event: ready"));

        let is_disabled = Property::from_signal(studio, |s| s.disabled);
        let is_read_only = Property::from_signal(studio, |s| s.read_only);
        let limited_counter = cx
            .derived(move |r| {
                let len = r.read(limited_state)?.text().chars().count();
                Ok(SharedString::from(format!("{len}/24 chars")))
            })
            .expect("char counter");
        let email_invalid = cx
            .derived(move |r| {
                let text = r.read(email_state)?.text();
                Ok(!text.is_empty() && !text.contains('@'))
            })
            .expect("email invalid derived");
        let email_hint = cx
            .derived(move |r| {
                Ok(if *r.read(email_invalid)? {
                    SharedString::from_static("Please include '@' in the email address.")
                } else {
                    SharedString::from_static("Looks valid.")
                })
            })
            .expect("email hint");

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
                        text("Solor Widgets · Input & TextArea Studio")
                            .text_size(px(22.0))
                            .font_weight(700),
                    )
                    .child(
                        text("Single-line TextInput, masked Password, and draggable TextArea with Plain defaults.")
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
                    )
                    .child(
                        Button::new("Read-Only")
                            .size(ControlSize::Sm)
                            .selected(Property::from_signal(studio, |s| s.read_only))
                            .on_press(move |cx| {
                                cx.update_in_place(studio, |s| s.read_only = !s.read_only)
                            }),
                    ),
            );

        let status_bar = div()
            .w_full()
            .px(px(14.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .border(px(1.0))
            .border_color(Property::from_signal(border_col, |&c| c))
            .bg(Property::from_signal(surface_bg, |&c| Background::from(c)))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .child(text(last_event).text_size(px(12.5)))
            .child(
                text("Shortcuts: Ctrl/Cmd+A/C/X/V · Ctrl+Z/Y · Ctrl+Enter submits TextArea")
                    .text_size(px(12.0))
                    .text_color(Property::from_signal(muted_col, |&c| c)),
            );

        let row_one = div()
            .w_full()
            .flex()
            .flex_row()
            .items_stretch()
            .gap(px(16.0))
            .child(
                card(
                    "Standard TextInput",
                    "Basic text, search icon + clearable, max_length(24), and reactive validation.",
                    surface_bg,
                    border_col,
                    muted_col,
                )
                .flex_1()
                .min_w(px(0.0))
                .child(labeled_field(
                    "Display Name (Custom Prefix Icon + Suffix Action)",
                    muted_col,
                    TextInput::new(name_state)
                        .full_width(true)
                        .prefix_icon(IconSource::builtin(BuiltinIcon::Eye))
                        .suffix_action(
                            BuiltinIcon::Search,
                            "Inspect current name",
                            move |cx| {
                                let current = cx.read(name_state)?.text().to_owned();
                                cx.set(
                                    last_event,
                                    SharedString::from(format!("Action clicked: {current:?}")),
                                )
                            },
                        )
                        .placeholder("Enter full name...")
                        .disabled(is_disabled.clone())
                        .read_only(is_read_only.clone())
                        .style_with_cx(move |s, _, r| {
                            match r.read(studio)?.size {
                                ControlSize::Sm => s.font_size = px(13.0),
                                ControlSize::Md => {}
                                ControlSize::Lg => s.font_size = px(16.0),
                            }
                            Ok(())
                        })
                        .on_submit(move |val, cx| {
                            cx.set(
                                last_event,
                                SharedString::from(format!("Submitted name: {val:?}")),
                            )
                        }),
                ))
                .child(labeled_field(
                    "Search (Leading Icon + Clearable)",
                    muted_col,
                    TextInput::new(search_state)
                        .full_width(true)
                        .search_icon()
                        .clearable(true)
                        .placeholder("Filter widgets or press Enter...")
                        .disabled(is_disabled.clone())
                        .read_only(is_read_only.clone())
                        .on_change(move |val, cx| {
                            cx.set(last_event, SharedString::from(format!("Search changed: {val:?}")))
                        })
                        .on_submit(move |val, cx| {
                            cx.set(
                                last_event,
                                SharedString::from(format!("Search submitted: {val:?}")),
                            )
                        }),
                ))
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .flex_row()
                                .justify_between()
                                .child(
                                    text("Max Length (24 chars)")
                                        .text_size(px(12.5))
                                        .font_weight(500)
                                        .text_color(Property::from_signal(muted_col, |&c| c)),
                                )
                                .child(
                                    text(limited_counter)
                                        .text_size(px(12.0))
                                        .text_color(Property::from_signal(muted_col, |&c| c)),
                                ),
                        )
                        .child(
                            TextInput::new(limited_state)
                                .full_width(true)
                                .max_length(24)
                                .clearable(true)
                                .disabled(is_disabled.clone())
                                .read_only(is_read_only.clone()),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .flex()
                        .flex_col()
                        .items_stretch()
                        .gap(px(6.0))
                        .child(
                            text("Email (Reactive Invalid Variant)")
                                .text_size(px(12.5))
                                .font_weight(500)
                                .text_color(Property::from_signal(muted_col, |&c| c)),
                        )
                        .child(
                            TextInput::new(email_state)
                                .full_width(true)
                                .invalid(Property::from_signal(email_invalid, |&v| v))
                                .placeholder("name@example.com")
                                .disabled(is_disabled.clone())
                                .read_only(is_read_only.clone()),
                        )
                        .child(
                            text(email_hint)
                                .text_size(px(12.0))
                                .text_color(Property::from_signal(error_col, |&c| c)),
                        ),
                ),
            )
            .child(
                card(
                    "Password & Custom Parts / Scope",
                    "Display-layer password bullets, sibling reveal toggle, caret width/color & scoped theme.",
                    surface_bg,
                    border_col,
                    muted_col,
                )
                .flex_1()
                .min_w(px(0.0))
                .child(labeled_field(
                    "Password Input (Eye Toggle + Clearable)",
                    muted_col,
                    TextInput::password(password_state)
                        .full_width(true)
                        .clearable(true)
                        .placeholder("Password...")
                        .disabled(is_disabled.clone())
                        .read_only(is_read_only.clone())
                        .on_submit(move |val, cx| {
                            cx.set(
                                last_event,
                                SharedString::from(format!("Submitted password ({} chars)", val.chars().count())),
                            )
                        }),
                ))
                .child(labeled_field(
                    "Custom Style Override (Amber Focus + 3px Caret)",
                    muted_col,
                    TextInput::new(themed_state)
                        .full_width(true)
                        .style_with(|s, st| {
                            if st.focused || st.focus_visible {
                                s.focus_ring =
                                    FocusRingStyle::solid(rgba(0xd9770644), px(2.0), px(1.0));
                                s.border_fill = solor::Fill::Solid(rgb(0xd97706));
                            }
                            s.caret_color = rgb(0xd97706);
                            s.caret_width = px(3.0);
                            s.selection_bg = rgba(0xf59e0b44);
                            s.placeholder_color = rgb(0xb45309);
                        })
                        .placeholder("Type here...")
                        .disabled(is_disabled.clone())
                        .read_only(is_read_only.clone()),
                )),
            );

        let textarea_card = card(
            "TextArea & Drag Resize Handle",
            "Multiline editing with bottom-right grip dragging along Vertical, Both, or Disabled axes.",
            surface_bg,
            border_col,
            muted_col,
        )
        .w_full()
        .child(
            div()
                .w_full()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(16.0))
                .child(
                    labeled_field(
                        "Vertical Resize (Default · 4 Rows)",
                        muted_col,
                        TextArea::new(notes_state)
                            .full_width(true)
                            .rows(4)
                            .resize(TextAreaResize::Vertical)
                            .clearable(true)
                            .placeholder("Enter multiline notes...")
                            .disabled(is_disabled.clone())
                            .read_only(is_read_only.clone())
                            .on_submit(move |val, cx| {
                                cx.set(
                                    last_event,
                                    SharedString::from(format!(
                                        "TextArea submitted ({} bytes)",
                                        val.len()
                                    )),
                                )
                            }),
                    )
                    .flex_1()
                    .min_w(px(0.0)),
                )
                .child(
                    labeled_field(
                        "Both-Axis Resize (180x88 .. 520x260)",
                        muted_col,
                        TextArea::new(both_resize_state)
                            .rows(4)
                            .w(px(300.0))
                            .resize(TextAreaResize::Both)
                            .resize_limits(
                                solor::layout::Size {
                                    width: px(180.0),
                                    height: px(88.0),
                                },
                                solor::layout::Size {
                                    width: px(520.0),
                                    height: px(260.0),
                                },
                            )
                            .style_with(|s, _| s.resize_fg = rgb(0x2563eb))
                            .disabled(is_disabled.clone())
                            .read_only(is_read_only.clone()),
                    )
                    .flex_shrink(0.0),
                )
                .child(
                    labeled_field(
                        "Fixed (TextAreaResize::Disabled)",
                        muted_col,
                        TextArea::new(fixed_notes_state)
                            .full_width(true)
                            .rows(4)
                            .resizable(false)
                            .disabled(is_disabled)
                            .read_only(is_read_only),
                    )
                    .flex_1()
                    .min_w(px(0.0)),
                ),
        );

        let content = div()
            .w_full()
            .max_w(px(1100.0))
            .mx_auto()
            .p(px(24.0))
            .gap(px(18.0))
            .flex()
            .flex_col()
            .items_stretch()
            .child(header)
            .child(status_bar)
            .child(row_one)
            .child(textarea_card);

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

        provide_widget_theme(runtime, page)
    });

    run_window(
        WindowOptions::new("Solor Widgets · Input & TextArea Studio")
            .app_id("dev.solor.widgets.inputs")
            .size(px(1120.0), px(760.0)),
        solor::Ui::new(),
        root,
    )
}
