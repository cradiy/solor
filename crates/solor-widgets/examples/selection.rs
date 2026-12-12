//! Interactive Form Selection Studio showcasing Checkbox, Switch, and RadioGroup.
use anyhow::Result;
use solor::{
    Fill, Rgba, SharedString, Styled, component, div, px, rgb,
    style::{Background, Property},
    text,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window};
use solor_widgets::{
    BuiltinIcon, Button, Checkbox, Checked, ControlSize, IconSource, RadioGroup, RadioOption,
    Switch, ThemePalette, WidgetIcons, WidgetThemeRuntime, provide_icons, provide_widget_theme,
};

#[derive(Clone, Copy, PartialEq, Eq)]
struct StudioState {
    dark: bool,
    disabled: bool,
    size: ControlSize,
}

impl Default for StudioState {
    fn default() -> Self {
        Self {
            dark: false,
            disabled: false,
            size: ControlSize::Md,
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

fn main() -> Result<()> {
    let root = component(|cx| {
        let runtime = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        let studio = cx.signal(StudioState::default());

        let canvas_bg = palette_color(runtime, |p| p.canvas, cx);
        let surface_bg = palette_color(runtime, |p| p.surface, cx);
        let border_col = palette_color(runtime, |p| p.border, cx);
        let fg_col = palette_color(runtime, |p| p.foreground, cx);
        let muted_col = palette_color(runtime, |p| p.foreground_muted, cx);

        let notify_email = cx.signal(true);
        let notify_push = cx.signal(false);
        let notify_sms = cx.signal(false);
        let terms_accepted = cx.signal(false);
        let custom_check = cx.signal(true);

        let select_all_state = cx
            .derived(move |r| {
                let count = [
                    *r.read(notify_email)?,
                    *r.read(notify_push)?,
                    *r.read(notify_sms)?,
                ]
                .into_iter()
                .filter(|v| *v)
                .count();
                Ok(match count {
                    0 => Checked::Unchecked,
                    3 => Checked::Checked,
                    _ => Checked::Mixed,
                })
            })
            .expect("select all derived");

        let dark_toggle = cx.signal(false);
        let compact_mode = cx.signal(true);
        let auto_save = cx.signal(true);
        let invalid_switch = cx.signal(false);

        let plan_choice = cx.signal(Some(SharedString::from("pro")));
        let density_choice = cx.signal(Some(SharedString::from("comfortable")));
        let region_choice = cx.signal(None::<SharedString>);

        let last_event = cx.signal(SharedString::from_static("Last event: ready"));
        let is_disabled = Property::from_signal(studio, |s| s.disabled);

        let plan_readout = cx
            .derived(move |r| {
                let value = r.read(plan_choice)?.as_deref().unwrap_or("none").to_owned();
                Ok(SharedString::from(format!("Selected plan: {value}")))
            })
            .expect("plan readout");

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
                        text("Solor Widgets · Selection Controls Studio")
                            .text_size(px(22.0))
                            .font_weight(700),
                    )
                    .child(
                        text("Checkbox (tri-state), Switch (clickable & draggable), and RadioGroup (roving focus).")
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
                                cx.set(dark_toggle, next)?;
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
                text("Tab between controls · Space/Enter toggles · Arrows navigate RadioGroup")
                    .text_size(px(12.0))
                    .text_color(Property::from_signal(muted_col, |&c| c)),
            );

        let checkbox_card = card(
            "Checkbox & Tri-State",
            "Indeterminate parent control, custom icons, hidden label, and invalid validation.",
            surface_bg,
            border_col,
            muted_col,
        )
        .flex_1()
        .min_w(px(0.0))
        .child(
            Checkbox::new(select_all_state)
                .label("Select all notification channels")
                .disabled(is_disabled.clone())
                .style_with_cx(move |s, _, r| {
                    match r.read(studio)?.size {
                        ControlSize::Sm => s.label_size = px(12.5),
                        ControlSize::Md => {}
                        ControlSize::Lg => s.label_size = px(15.5),
                    }
                    Ok(())
                })
                .on_change(move |next, cx| {
                    cx.set(notify_email, next)?;
                    cx.set(notify_push, next)?;
                    cx.set(notify_sms, next)?;
                    cx.set(
                        last_event,
                        SharedString::from(format!("Select-all checkbox -> {next}")),
                    )
                }),
        )
        .child(
            div()
                .pl(px(20.0))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(8.0))
                .child(
                    Checkbox::new(notify_email)
                        .label("Email digest")
                        .disabled(is_disabled.clone())
                        .on_change(move |next, cx| cx.set(notify_email, next)),
                )
                .child(
                    Checkbox::new(notify_push)
                        .label("Push alerts")
                        .disabled(is_disabled.clone())
                        .on_change(move |next, cx| cx.set(notify_push, next)),
                )
                .child(
                    Checkbox::new(notify_sms)
                        .label("SMS verification")
                        .disabled(is_disabled.clone())
                        .on_change(move |next, cx| cx.set(notify_sms, next)),
                ),
        )
        .child(
            Checkbox::new(terms_accepted)
                .label("Accept required privacy policy")
                .variant("invalid")
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| {
                    cx.set(terms_accepted, next)?;
                    cx.set(
                        last_event,
                        SharedString::from(format!("Required terms -> {next}")),
                    )
                }),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.0))
                .child(provide_icons(
                    WidgetIcons::default().check(IconSource::custom(|icon_cx, _cx| {
                        let color_sig = icon_cx.color;
                        div()
                            .w(icon_cx.size.clone())
                            .h(icon_cx.size.clone())
                            .rounded(px(999.0))
                            .bg(Property::from_signal(color_sig, |&c| Background::from(c)))
                    })),
                    Checkbox::new(custom_check)
                        .label("Custom teal dot glyph")
                        .style_with(|s, st| {
                            if !matches!(st.checked, Checked::Unchecked) {
                                s.indicator_bg = Fill::Solid(rgb(0x0f766e));
                                s.indicator_border_color = rgb(0x0f766e);
                            }
                        })
                        .disabled(is_disabled.clone())
                        .on_change(move |next, cx| cx.set(custom_check, next)),
                ))
                .child(
                    Checkbox::new(notify_email)
                        .label("Compact icon-only checkbox")
                        .label_visible(false)
                        .size(ControlSize::Sm)
                        .disabled(is_disabled.clone())
                        .on_change(move |next, cx| cx.set(notify_email, next)),
                ),
        );

        let switch_card = card(
            "Switch & Thumb Drag",
            "Click, Space/Enter, horizontal thumb drag, and optional thumb icons/text.",
            surface_bg,
            border_col,
            muted_col,
        )
        .flex_1()
        .min_w(px(0.0))
        .child(
            Switch::new(dark_toggle)
                .label("Follow dark appearance")
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| {
                    cx.set(dark_toggle, next)?;
                    cx.update_in_place(studio, |s| s.dark = next)?;
                    runtime.set(
                        cx,
                        if next {
                            NeutralTheme::dark()
                        } else {
                            NeutralTheme::light()
                        },
                    )?;
                    cx.set(
                        last_event,
                        SharedString::from(format!("Dark switch -> {next}")),
                    )
                }),
        )
        .child(
            Switch::new(compact_mode)
                .label("Compact density (thumb glyph)")
                .checked_content(BuiltinIcon::Check)
                .unchecked_content(BuiltinIcon::Minus)
                .size(ControlSize::Lg)
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| {
                    cx.set(compact_mode, next)?;
                    cx.set(
                        last_event,
                        SharedString::from(format!("Compact switch -> {next}")),
                    )
                }),
        )
        .child(
            Switch::new(auto_save)
                .label("Auto-save drafts (text thumb)")
                .checked_content("ON")
                .unchecked_content("NO")
                .w(px(58.0))
                .h(px(28.0))
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| cx.set(auto_save, next)),
        )
        .child(
            Switch::new(invalid_switch)
                .label("Invalid required toggle")
                .variant("invalid")
                .size(ControlSize::Sm)
                .disabled(is_disabled.clone())
                .on_change(move |next, cx| cx.set(invalid_switch, next)),
        );

        let radio_card = card(
            "RadioGroup & Roving Focus",
            "Vertical & horizontal groups, disabled items, single Tab stop, arrow wrapping.",
            surface_bg,
            border_col,
            muted_col,
        )
        .flex_1()
        .min_w(px(0.0))
        .child(
            RadioGroup::new(
                [
                    RadioOption::new("free", "Starter Plan (Free)"),
                    RadioOption::new("pro", "Pro Workspace"),
                    RadioOption::new("legacy", "Legacy Tier (Disabled)").disabled(true),
                    RadioOption::new("enterprise", "Enterprise Cluster"),
                ],
                plan_choice,
            )
            .accessible_label("Billing tier")
            .disabled(is_disabled.clone())
            .on_change(move |value, cx| {
                cx.set(plan_choice, Some(value.clone()))?;
                cx.set(
                    last_event,
                    SharedString::from(format!("Plan radio -> {value}")),
                )
            }),
        )
        .child(text(plan_readout).text_size(px(12.5)))
        .child(
            RadioGroup::new(
                [
                    RadioOption::new("compact", "Compact"),
                    RadioOption::new("comfortable", "Comfortable"),
                    RadioOption::new("spacious", "Spacious"),
                ],
                density_choice,
            )
            .horizontal(true)
            .size(ControlSize::Sm)
            .accessible_label("Layout density")
            .disabled(is_disabled.clone())
            .on_change(move |value, cx| cx.set(density_choice, Some(value))),
        )
        .child(
            RadioGroup::new(
                [
                    RadioOption::new("us", "US East"),
                    RadioOption::new("eu", "EU West"),
                ],
                region_choice,
            )
            .horizontal(true)
            .variant("invalid")
            .accessible_label("Required region")
            .disabled(is_disabled)
            .on_change(move |value, cx| cx.set(region_choice, Some(value))),
        );

        let body = div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .p(px(24.0))
            .gap(px(16.0))
            .bg(Property::from_signal(canvas_bg, |&c| Background::from(c)))
            .text_color(Property::from_signal(fg_col, |&c| c))
            .child(header)
            .child(status_bar)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_row()
                    .items_stretch()
                    .gap(px(16.0))
                    .child(checkbox_card)
                    .child(switch_card)
                    .child(radio_card),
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
            .child(body);

        provide_widget_theme(runtime, page)
    });

    run_window(
        WindowOptions::new("Solor Widgets · Selection Controls Studio")
            .app_id("dev.solor.widgets.selection")
            .size(px(1160.0), px(620.0)),
        solor::Ui::new(),
        root,
    )
}
