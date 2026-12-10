//! Design system selection and a widget sampler for comparing design packs.
use std::{cell::RefCell, rc::Rc, task::Waker};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Div, IntoElement, Length, ReadContext, Rgba, SharedString, Signal,
    Styled, TransitionProperty, div, platform::WindowHandle, px, rgb, style::BoxShadow, text,
};
use solor_material3::{
    ColorSpec, Elevation, FabMenu, FabMenuItem, LoadingIndicator, M3InputExt,
    Material3DesignPackExt, MotionScheme, SchemeOptions, SchemeVariant, ShapeScale, SpringToken,
    TypeRole,
};
use solor_widgets::{
    Alert, AlertKind, AppBar, Badge, BadgeContent, BottomSheet, BuiltinIcon, Button, ButtonGroup,
    ButtonGroupItem, Card, Checkbox, DesignPack, FloatingToolbar, IconSource, ListItem,
    NavigationBar, NavigationBarItem, NavigationRail, NavigationRailItem, Progress, ProgressShape,
    RadioGroup, RadioOption, ResolveContext, SearchBar, Segment, Segmented, Select, SelectOption,
    Slider, SplitButton, StyleValue, Switch, Tab, Tabs, Tag, TextInput, ThemeRuntime, Token,
    ToolbarItem,
};

use crate::{LINE, label};

const DESIGNS: [(&str, &str); 2] = [("neutral", "Neutral"), ("material3", "Material 3")];
const SEEDS: [u32; 6] = [0x6750a4, 0x0b57d0, 0x146c2e, 0xb3261e, 0x8c4f00, 0x006a6a];
const CONTRASTS: [(&str, f32); 3] = [("Standard", 0.0), ("Medium", 0.5), ("High", 1.0)];

fn variant_name(variant: SchemeVariant) -> &'static str {
    match variant {
        SchemeVariant::TonalSpot => "Tonal spot",
        SchemeVariant::Neutral => "Neutral",
        SchemeVariant::Monochrome => "Monochrome",
        SchemeVariant::Vibrant => "Vibrant",
        SchemeVariant::Expressive => "Expressive",
        SchemeVariant::Fidelity => "Fidelity",
        SchemeVariant::Content => "Content",
        SchemeVariant::Rainbow => "Rainbow",
        SchemeVariant::FruitSalad => "Fruit salad",
    }
}

/// Application-wide design selection shared by the header and the design page.
#[derive(Clone, Copy)]
pub(super) struct DesignControls {
    theme: ThemeRuntime,
    design: Signal<SharedString>,
    mode: Signal<SharedString>,
    variant: Signal<SharedString>,
    contrast: Signal<SharedString>,
    seed: Signal<Rgba>,
    material: Signal<bool>,
}

impl DesignControls {
    pub(super) fn new(cx: &mut Context<'_>, theme: ThemeRuntime) -> Self {
        let design = cx.signal(SharedString::from(DESIGNS[0].0));
        let material = cx
            .derived(move |r| Ok(r.read(design)?.as_str() == "material3"))
            .expect("material design flag");
        Self {
            theme,
            design,
            mode: cx.signal(SharedString::from("light")),
            variant: cx.signal(SharedString::from(variant_name(SchemeVariant::TonalSpot))),
            contrast: cx.signal(SharedString::from(CONTRASTS[0].0)),
            seed: cx.signal(rgb(SEEDS[0])),
            material,
        }
    }

    /// Synchronizes the host window's reduced-motion accessibility setting into [`ThemeRuntime`].
    pub(super) fn bind_window(self, cx: &mut Context<'_>, window: &WindowHandle) {
        #[derive(Default)]
        struct MotionSync {
            reduced: bool,
            dirty: bool,
            waker: Option<Waker>,
        }

        let initial = window.prefers_reduced_motion();
        let _ = self.theme.set_reduced_motion(cx, initial);
        let sync = Rc::new(RefCell::new(MotionSync {
            reduced: initial,
            dirty: false,
            waker: None,
        }));
        let observed = Rc::clone(&sync);
        window
            .observe_reduced_motion(move |reduced| {
                let mut state = observed.borrow_mut();
                if state.reduced != reduced {
                    state.reduced = reduced;
                    state.dirty = true;
                    if let Some(waker) = state.waker.take() {
                        waker.wake();
                    }
                }
            })
            .bind_to(cx);

        let state_sig = self.theme.state_signal();
        cx.spawn(move |async_cx| async move {
            let mut current = initial;
            loop {
                let next = std::future::poll_fn(|task_cx| {
                    let mut state = sync.borrow_mut();
                    if state.dirty {
                        state.dirty = false;
                        std::task::Poll::Ready(state.reduced)
                    } else {
                        state.waker = Some(task_cx.waker().clone());
                        std::task::Poll::Pending
                    }
                })
                .await;
                if next != current {
                    current = next;
                    async_cx.update_in_place(state_sig, |s| s.reduced_motion = current)?;
                }
            }
        });
    }

    fn pack(self, cx: &Context<'_>) -> Result<DesignPack> {
        if cx.read(self.design)?.as_str() != "material3" {
            return Ok(DesignPack::neutral());
        }
        let variant = cx.read(self.variant)?.clone();
        let contrast = cx.read(self.contrast)?.clone();
        Ok(DesignPack::material3(SchemeOptions {
            seed: *cx.read(self.seed)?,
            variant: SchemeVariant::ALL
                .into_iter()
                .find(|v| variant_name(*v) == variant.as_str())
                .unwrap_or_default(),
            contrast: CONTRASTS
                .iter()
                .find(|(name, _)| *name == contrast.as_str())
                .map_or(0.0, |(_, level)| *level),
            spec: ColorSpec::Spec2025,
        }))
    }

    fn apply(self, cx: &mut Context<'_>) -> Result<()> {
        let pack = self.pack(cx)?;
        self.theme.apply_design(cx, pack)?;
        let mode = cx.read(self.mode)?.to_string();
        self.theme.set_mode(cx, mode)?;
        Ok(())
    }

    /// Compact design switch for the gallery header.
    pub(super) fn switch(self) -> impl IntoElement {
        div().w(px(208.)).child(
            Segmented::new(
                DESIGNS.map(|(id, name)| Segment::new(id, name)),
                self.design,
            )
            .full_width(true)
            .on_change(move |_, cx| self.apply(cx)),
        )
    }

    fn options(self, cx: &mut Context<'_>) -> Div {
        let caption_color = themed(cx, self.theme, "foreground_secondary");
        let mode = Segmented::new(
            [("light", "Light"), ("dark", "Dark")].map(|(id, name)| Segment::new(id, name)),
            self.mode,
        )
        .on_change(move |_, cx| self.apply(cx));
        let variant = Select::new(
            self.variant,
            SchemeVariant::ALL
                .map(|v| SelectOption::new(variant_name(v), variant_name(v)))
                .to_vec(),
        )
        .disabled(solor::style::Property::from_signal(self.material, |m| !*m))
        .on_change(move |_, cx| self.apply(cx));
        let contrast = Segmented::new(
            CONTRASTS.map(|(name, _)| Segment::new(name, name)),
            self.contrast,
        )
        .disabled(solor::style::Property::from_signal(self.material, |m| !*m))
        .on_change(move |_, cx| self.apply(cx));
        let seeds = div().flex_row().gap(px(6.)).children(SEEDS.map(|seed| {
            let color = rgb(seed);
            div()
                .size(px(26.))
                .rounded(px(13.))
                .bg(color)
                .cursor_pointer()
                .on_click(move |cx| {
                    cx.set(self.seed, color)?;
                    if *cx.read(self.material)? {
                        self.apply(cx)?;
                    }
                    Ok(())
                })
        }));
        div()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(18.))
            .child(field("Design", caption_color, self.switch()))
            .child(field("Mode", caption_color, mode))
            .child(field(
                "Scheme",
                caption_color,
                div().w(px(150.)).child(variant),
            ))
            .child(field("Contrast", caption_color, contrast))
            .child(field("Seed", caption_color, seeds))
    }
}

fn field(caption: &'static str, color: Signal<Rgba>, control: impl IntoElement) -> Div {
    div()
        .gap(px(6.))
        .child(label(caption, 12., 16.).text_color(color))
        .child(control)
}

fn resolve(r: &ReadContext<'_>, theme: ThemeRuntime, token: &str) -> Result<Rgba> {
    let state = r.read(theme.state_signal())?;
    let context = ResolveContext::new(state.store.theme(), state.store.mode(), &state.style_set)?;
    // Material roles are absent from the neutral pack; render them transparent there.
    Ok(context
        .resolve(&StyleValue::from(Token::<Rgba>::new(token)))
        .unwrap_or(Rgba::new(0, 0, 0, 0)))
}

fn themed(cx: &mut Context<'_>, theme: ThemeRuntime, token: &'static str) -> Signal<Rgba> {
    cx.derived(move |r| resolve(r, theme, token))
        .expect("themed color")
}

fn swatches(
    cx: &mut Context<'_>,
    theme: ThemeRuntime,
    pairs: &[(&'static str, &'static str)],
) -> Div {
    div()
        .flex_row()
        .flex_wrap()
        .gap(px(8.))
        .children(pairs.iter().map(|&(fill, ink)| {
            div()
                .w(px(168.))
                .h(px(64.))
                .p(px(10.))
                .rounded(px(10.))
                .border(px(1.))
                .border_color(LINE)
                .justify_end()
                .bg(themed(cx, theme, fill))
                .text_color(themed(cx, theme, ink))
                .child(text(fill).text_size(px(12.)).line_height(px(16.)))
        }))
}

fn row(caption: &'static str, color: Signal<Rgba>, content: impl IntoElement) -> Div {
    div()
        .flex_row()
        .items_center()
        .gap(px(16.))
        .child(
            div()
                .w(px(96.))
                .flex_shrink(0.)
                .child(label(caption, 13., 18.).text_color(color)),
        )
        .child(div().flex_1().min_w(px(0.)).items_stretch().child(content))
}

fn sampler(cx: &mut Context<'_>, theme: ThemeRuntime, material: Signal<bool>) -> Div {
    let caption_color = themed(cx, theme, "foreground_secondary");
    let name = cx.signal(solor::text::TextInputState::new(""));
    let email = cx.signal(solor::text::TextInputState::new(""));
    let fruit = cx.signal(Some(SharedString::from("apple")));
    let group_mode = cx.signal(SharedString::from("week"));
    let split_open = cx.signal(false);
    let checked = cx.signal(true);
    let switched = cx.signal(true);
    let radio = cx.signal(Some(SharedString::from("comfortable")));
    let volume = cx.signal(40.0_f64);
    let playback = cx.signal(55.0_f64);
    let wavy_playing = cx.signal(false);
    let play_label = cx
        .derived(move |r| {
            Ok(if *r.read(wavy_playing)? {
                SharedString::from_static("Pause wave")
            } else {
                SharedString::from_static("Play wave")
            })
        })
        .expect("wave toggle label");
    let tab = cx.signal(SharedString::from("overview"));
    let density = cx.signal(SharedString::from("Day"));
    let buttons = div()
        .flex_row()
        .flex_wrap()
        .gap(px(10.))
        .child(Button::new("Primary").variant("primary"))
        .child(Button::new("Secondary").variant("secondary"))
        .child(Button::new("Dashed").variant("dashed"))
        .child(Button::new("Text").variant("text"))
        .child(Button::new("Delete").variant("destructive"))
        .child(Button::new("Disabled").disabled(true));
    let button_groups = div()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(14.))
        .child(ButtonGroup::new(
            group_mode,
            [
                ButtonGroupItem::new(SharedString::from("day"), "Day"),
                ButtonGroupItem::new(SharedString::from("week"), "Week"),
                ButtonGroupItem::new(SharedString::from("month"), "Month"),
            ],
        ))
        .child(SplitButton::new("Publish").open(split_open));
    let inputs = div()
        .flex_row()
        .flex_wrap()
        .items_end()
        .gap(px(12.))
        .child(
            div().w(px(220.)).child(
                TextInput::new(name)
                    .label("Workspace")
                    .placeholder("solor-app"),
            ),
        )
        .child(
            div().w(px(220.)).child(
                TextInput::new(email)
                    .variant("outlined")
                    .label("Email")
                    .placeholder("you@example.com"),
            ),
        )
        .child(div().w(px(180.)).child(Select::new(
            fruit,
            vec![
                SelectOption::new("apple", "Apple"),
                SelectOption::new("pear", "Pear"),
                SelectOption::new("plum", "Plum"),
            ],
        )));
    let selection = div()
        .flex_row()
        .items_center()
        .gap(px(18.))
        .child(Checkbox::new(checked).label("Notifications"))
        .child(Switch::new(switched).label("Wi-Fi"))
        .child(RadioGroup::new(
            [
                RadioOption::new("compact", "Compact"),
                RadioOption::new("comfortable", "Comfortable"),
            ],
            radio,
        ));
    let ranges = div()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(18.))
        .child(div().w(px(220.)).child(Slider::new(volume)))
        .child(
            div()
                .w(px(220.))
                .child(Slider::new(playback).wavy(true).wavy_animated(wavy_playing)),
        )
        .child(div().w(px(180.)).child(Progress::new(0.62)))
        .child(
            div().w(px(180.)).child(
                Progress::new(0.62)
                    .shape(ProgressShape::Wavy)
                    .animated(wavy_playing),
            ),
        )
        .child(
            Button::new(play_label)
                .variant("secondary")
                .size(solor_widgets::ControlSize::Sm)
                .on_press(move |cx| cx.update(wavy_playing, |v| *v = !*v)),
        )
        .child(Progress::new(0.62).shape(ProgressShape::Ring))
        .child(
            Progress::new(0.62)
                .shape(ProgressShape::WavyRing)
                .animated(wavy_playing),
        );
    let navigation = div()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(18.))
        .child(Tabs::new(
            [
                Tab::new("overview", "Overview"),
                Tab::new("activity", "Activity"),
                Tab::new("settings", "Settings"),
            ],
            tab,
        ))
        .child(Segmented::new(
            ["Day", "Week", "Month"].map(|v| Segment::new(v, v)),
            density,
        ));
    let labels = div()
        .flex_row()
        .items_center()
        .gap(px(10.))
        .child(Tag::new("Design"))
        .child(Tag::new("Outline").variant("outline"))
        .child(Badge::new(BadgeContent::Count(8)))
        .child(Badge::new(BadgeContent::Dot));
    let alerts = div().items_stretch().gap(px(8.)).children(
        [
            (AlertKind::Info, "Sync is scheduled"),
            (AlertKind::Success, "Changes saved"),
            (AlertKind::Warning, "Storage almost full"),
            (AlertKind::Error, "Upload failed"),
        ]
        .map(|(kind, title)| Alert::new(title).kind(kind)),
    );
    let active_section = cx.signal(SharedString::from("explore"));
    let fab_open = cx.signal(false);
    let active_tool = cx.signal(SharedString::from("layers"));
    let media_playing = cx.signal(false);
    let media_pos = cx.signal(55.0_f64);
    let playback_speed = cx.signal(SharedString::from("1x"));
    let app_bar_scrolled = cx.signal(false);
    let selected_item = cx.signal(0_usize);
    let search_state = cx.signal(solor::text::TextInputState::new(""));
    let sheet_open = cx.signal(false);

    let play_btn_label = cx
        .derived(move |r| {
            Ok(if *r.read(media_playing)? {
                SharedString::from_static("Pause")
            } else {
                SharedString::from_static("Play")
            })
        })
        .expect("media play label");
    let media_subtitle = cx
        .derived(move |r| {
            let pct = *r.read(media_pos)?;
            let total_secs = 210.0;
            let cur = (total_secs * (pct / 100.0)).round() as u32;
            let spd = r.read(playback_speed)?;
            let state_word = if *r.read(media_playing)? {
                "Playing"
            } else {
                "Paused"
            };
            Ok(SharedString::from(format!(
                "{state_word} · {:02}:{:02} / 03:30 · {spd}",
                cur / 60,
                cur % 60
            )))
        })
        .expect("media subtitle");
    let tool_status = cx
        .derived(move |r| {
            let t = r.read(active_tool)?;
            let sec = r.read(active_section)?;
            Ok(SharedString::from(format!(
                "Section: {sec} · Active tool: {t}"
            )))
        })
        .expect("tool status");

    let mut item_matches = |idx: usize, title: &'static str, desc: &'static str| {
        cx.derived(move |r| {
            let q = r.read(search_state)?.text().trim().to_ascii_lowercase();
            if q.is_empty() {
                return Ok(true);
            }
            Ok(title.to_ascii_lowercase().contains(&q)
                || desc.to_ascii_lowercase().contains(&q)
                || (idx == 0 && q == "system"))
        })
        .expect("item filter")
    };
    let show_0 = item_matches(
        0,
        "Design tokens",
        "HCT roles, type scale, and motion curves",
    );
    let show_1 = item_matches(1, "Surface recipes", "Neutral and Material 3 share one API");
    let show_2 = item_matches(2, "Expressive motion", "Damped springs and wavy indicators");
    let sel_0 = cx
        .derived(move |r| Ok(*r.read(selected_item)? == 0))
        .expect("sel0");
    let sel_1 = cx
        .derived(move |r| Ok(*r.read(selected_item)? == 1))
        .expect("sel1");
    let sel_2 = cx
        .derived(move |r| Ok(*r.read(selected_item)? == 2))
        .expect("sel2");

    let workspace_scenario = div()
        .relative()
        .flex_row()
        .items_stretch()
        .gap(px(16.))
        .p(px(16.))
        .rounded(px(20.))
        .bg(themed(cx, theme, "canvas"))
        .border(px(1.))
        .border_color(themed(cx, theme, "edge"))
        .child(
            NavigationRail::new(
                active_section,
                [
                    NavigationRailItem::new(SharedString::from("explore"), "Explore")
                        .icon(IconSource::builtin(BuiltinIcon::Search)),
                    NavigationRailItem::new(SharedString::from("media"), "Media")
                        .icon(IconSource::builtin(BuiltinIcon::Calendar)),
                    NavigationRailItem::new(SharedString::from("library"), "Library")
                        .icon(IconSource::builtin(BuiltinIcon::CircleCheck)),
                ],
            )
            .header(
                Button::new("+ Quick sheet")
                    .variant("primary")
                    .on_press(move |cx| cx.set(sheet_open, true)),
            ),
        )
        .child(
            div()
                .flex_col()
                .flex_1()
                .min_w(px(0.))
                .items_stretch()
                .gap(px(14.))
                .child(
                    AppBar::new("Solor Workspace")
                        .scrolled(app_bar_scrolled)
                        .action(
                            div().w(px(240.)).items_stretch().child(
                                SearchBar::new(search_state).placeholder("Filter workspace..."),
                            ),
                        )
                        .action(
                            Button::new("Elevate")
                                .variant("secondary")
                                .size(solor_widgets::ControlSize::Sm)
                                .on_press(move |cx| cx.update(app_bar_scrolled, |v| *v = !*v)),
                        ),
                )
                .child(
                    div()
                        .flex_row()
                        .flex_wrap()
                        .items_stretch()
                        .gap(px(14.))
                        .child(
                            div().flex_1().min_w(px(300.)).child(
                                Card::new()
                                    .variant("elevated")
                                    .title("Ambient Focus — Track 04")
                                    .subtitle(media_subtitle)
                                    .child(
                                        div()
                                            .flex_row()
                                            .items_center()
                                            .gap(px(12.))
                                            .child(
                                                Button::new(play_btn_label)
                                                    .variant("primary")
                                                    .size(solor_widgets::ControlSize::Sm)
                                                    .on_press(move |cx| {
                                                        cx.update(media_playing, |v| *v = !*v)
                                                    }),
                                            )
                                            .child(
                                                div().flex_1().min_w(px(140.)).child(
                                                    Slider::new(media_pos)
                                                        .wavy(true)
                                                        .wavy_animated(media_playing),
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_row()
                                            .flex_wrap()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(10.))
                                            .child(ButtonGroup::new(
                                                playback_speed,
                                                [
                                                    ButtonGroupItem::new(
                                                        SharedString::from("1x"),
                                                        "1x",
                                                    ),
                                                    ButtonGroupItem::new(
                                                        SharedString::from("1.5x"),
                                                        "1.5x",
                                                    ),
                                                    ButtonGroupItem::new(
                                                        SharedString::from("2x"),
                                                        "2x",
                                                    ),
                                                ],
                                            ))
                                            .child(
                                                div()
                                                    .flex_row()
                                                    .items_center()
                                                    .gap(px(10.))
                                                    .child(
                                                        Progress::new(0.65)
                                                            .shape(ProgressShape::WavyRing)
                                                            .animated(media_playing),
                                                    )
                                                    .child_when(material, move || {
                                                        LoadingIndicator::new()
                                                            .size(solor_widgets::ControlSize::Sm)
                                                            .animated(media_playing)
                                                    }),
                                            ),
                                    ),
                            ),
                        )
                        .child(
                            div().w(px(340.)).child(
                                Card::new()
                                    .variant("filled")
                                    .title("Canvas inspector")
                                    .subtitle(tool_status)
                                    .child(FloatingToolbar::new(
                                        active_tool,
                                        [
                                            ToolbarItem::new(SharedString::from("draw"), "Draw"),
                                            ToolbarItem::new(SharedString::from("crop"), "Crop"),
                                            ToolbarItem::new(
                                                SharedString::from("layers"),
                                                "Layers",
                                            ),
                                            ToolbarItem::new(SharedString::from("tune"), "Tune"),
                                        ],
                                    ))
                                    .child(
                                        div().pt(px(4.)).child(
                                            Progress::new(0.62)
                                                .shape(ProgressShape::Wavy)
                                                .animated(media_playing),
                                        ),
                                    ),
                            ),
                        ),
                )
                .child(
                    Card::new()
                        .variant("outlined")
                        .title("Recent files")
                        .subtitle("Type in the search bar above to filter live")
                        .child(
                            div()
                                .flex_col()
                                .items_stretch()
                                .gap(px(4.))
                                .child_when(show_0, move || {
                                    ListItem::new("Design tokens")
                                        .overline("SYSTEM")
                                        .supporting("HCT roles, type scale, and motion curves")
                                        .selected(sel_0)
                                        .on_press(move |cx| cx.set(selected_item, 0))
                                })
                                .child_when(show_1, move || {
                                    ListItem::new("Surface recipes")
                                        .supporting("Neutral and Material 3 share one API")
                                        .selected(sel_1)
                                        .on_press(move |cx| cx.set(selected_item, 1))
                                })
                                .child_when(show_2, move || {
                                    ListItem::new("Expressive motion")
                                        .supporting("Damped springs and wavy indicators")
                                        .selected(sel_2)
                                        .on_press(move |cx| cx.set(selected_item, 2))
                                }),
                        ),
                )
                .child(
                    div().flex_row().items_center().justify_between().child(
                        div().w(px(340.)).child(NavigationBar::new(
                            active_section,
                            [
                                NavigationBarItem::new(SharedString::from("explore"), "Explore")
                                    .icon(IconSource::builtin(BuiltinIcon::Search)),
                                NavigationBarItem::new(SharedString::from("media"), "Media")
                                    .icon(IconSource::builtin(BuiltinIcon::Calendar)),
                                NavigationBarItem::new(SharedString::from("library"), "Library")
                                    .icon(IconSource::builtin(BuiltinIcon::CircleCheck)),
                            ],
                        )),
                    ),
                ),
        )
        .child_when(material, move || {
            div()
                .absolute()
                .right(px(20.))
                .bottom(px(20.))
                .child(FabMenu::new(
                    fab_open,
                    [
                        FabMenuItem::new("Quick sheet")
                            .icon(IconSource::builtin(BuiltinIcon::Plus))
                            .on_press(move |cx| cx.set(sheet_open, true)),
                        FabMenuItem::new("Play / Pause")
                            .icon(IconSource::builtin(BuiltinIcon::Check))
                            .on_press(move |cx| cx.update(media_playing, |v| *v = !*v)),
                        FabMenuItem::new("Clear filter")
                            .icon(IconSource::builtin(BuiltinIcon::Search))
                            .on_press(move |cx| {
                                cx.update_in_place(search_state, |s| {
                                    s.edit_transaction(|s| {
                                        s.select_all();
                                        s.commit("");
                                    });
                                })
                            }),
                    ],
                ))
        })
        .child(
            BottomSheet::new(sheet_open)
                .title("Workspace quick actions")
                .description("Drag the handle down, click outside, or press Esc to dismiss.")
                .content(move |cx| {
                    let action_badge = |cx: &mut Context<'_>, icon: BuiltinIcon| {
                        let icon_ctx = solor_widgets::IconContext {
                            size: solor::style::Property::from(Length::from(px(18.))),
                            color: themed(cx, theme, "primary_foreground"),
                        };
                        div()
                            .w(px(36.))
                            .h(px(36.))
                            .rounded(px(10.))
                            .bg(themed(cx, theme, "primary_subtle"))
                            .items_center()
                            .justify_center()
                            .child(IconSource::builtin(icon).render(&icon_ctx, cx))
                    };
                    div()
                        .flex_col()
                        .items_stretch()
                        .gap(px(8.))
                        .child(
                            ListItem::new("Toggle media playback")
                                .supporting("Starts or pauses wavy scrubber, ring, and loader")
                                .leading(action_badge(cx, BuiltinIcon::CircleCheck))
                                .on_press(move |cx| {
                                    cx.update(media_playing, |v| *v = !*v)?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Toggle top bar elevation")
                                .supporting("Switches AppBar between resting and scrolled surface")
                                .leading(action_badge(cx, BuiltinIcon::Calendar))
                                .on_press(move |cx| {
                                    cx.update(app_bar_scrolled, |v| *v = !*v)?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                })
                .footer(move |_| {
                    div()
                        .flex_row()
                        .items_center()
                        .gap(px(8.))
                        .child(
                            Button::new("Cancel")
                                .variant("text")
                                .on_press(move |cx| cx.set(sheet_open, false)),
                        )
                        .child(
                            Button::new("Done")
                                .variant("primary")
                                .on_press(move |cx| cx.set(sheet_open, false)),
                        )
                }),
        );

    div()
        .items_stretch()
        .gap(px(16.))
        .p(px(20.))
        .rounded(px(16.))
        .bg(themed(cx, theme, "surface"))
        .text_color(themed(cx, theme, "foreground"))
        .child(workspace_scenario)
        .child(row("Buttons", caption_color, buttons))
        .child(row("Button groups", caption_color, button_groups))
        .child(row("Inputs", caption_color, inputs))
        .child(row("Selection", caption_color, selection))
        .child(row("Ranges", caption_color, ranges))
        .child(row("Navigation", caption_color, navigation))
        .child(row("Labels", caption_color, labels))
        .child(row(
            "Alerts",
            caption_color,
            div().w(px(420.)).items_stretch().child(alerts),
        ))
}

const SEMANTIC: [(&str, &str); 14] = [
    ("canvas", "foreground"),
    ("surface", "foreground"),
    ("surface_raised", "foreground"),
    ("muted_surface", "foreground_secondary"),
    ("primary", "on_primary"),
    ("primary_subtle", "primary_foreground"),
    ("accent", "on_accent"),
    ("accent_subtle", "accent_foreground"),
    ("success", "on_success"),
    ("warning", "on_warning"),
    ("error", "on_error"),
    ("info", "on_info"),
    ("edge", "foreground"),
    ("surface_inverse", "foreground_inverse"),
];

const ROLES: [(&str, &str); 18] = [
    ("m3_primary", "m3_on_primary"),
    ("m3_primary_container", "m3_on_primary_container"),
    ("m3_secondary", "m3_on_secondary"),
    ("m3_secondary_container", "m3_on_secondary_container"),
    ("m3_tertiary", "m3_on_tertiary"),
    ("m3_tertiary_container", "m3_on_tertiary_container"),
    ("m3_error", "m3_on_error"),
    ("m3_error_container", "m3_on_error_container"),
    ("m3_surface_dim", "m3_on_surface"),
    ("m3_surface", "m3_on_surface"),
    ("m3_surface_bright", "m3_on_surface"),
    ("m3_surface_container_lowest", "m3_on_surface"),
    ("m3_surface_container_low", "m3_on_surface"),
    ("m3_surface_container", "m3_on_surface"),
    ("m3_surface_container_high", "m3_on_surface"),
    ("m3_surface_container_highest", "m3_on_surface"),
    ("m3_inverse_surface", "m3_inverse_on_surface"),
    ("m3_outline", "m3_surface"),
];

fn m3_foundations(cx: &mut Context<'_>, theme: ThemeRuntime) -> Div {
    let morphed = cx.signal(false);
    let morph_radius = solor::style::Property::from_signal(morphed, |active| {
        AbsoluteLength::from(if *active {
            ShapeScale::Small.radius()
        } else {
            ShapeScale::Full.radius()
        })
    });
    let spring_expanded = cx.signal(false);
    let spring_width = solor::style::Property::from_signal(spring_expanded, |expanded| {
        Length::from(px(if *expanded { 280.0 } else { 88.0 }))
    });

    let shapes = div()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .children(ShapeScale::ALL.map(|shape| {
            div()
                .w(px(74.))
                .h(px(48.))
                .rounded(shape.radius())
                .bg(themed(cx, theme, "m3_secondary_container"))
                .text_color(themed(cx, theme, "m3_on_secondary_container"))
                .items_center()
                .justify_center()
                .child(text(shape.label()).text_size(px(12.)).line_height(px(16.)))
        }))
        .child(
            div()
                .h(px(48.))
                .px(px(20.))
                .rounded(morph_radius)
                .transition(
                    TransitionProperty::BorderRadius,
                    SpringToken::FastSpatial.transition(MotionScheme::Expressive),
                )
                .bg(themed(cx, theme, "m3_primary"))
                .text_color(themed(cx, theme, "m3_on_primary"))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .on_click(move |cx| cx.update(morphed, |v| *v = !*v))
                .child(
                    text("Click to morph")
                        .text_size(px(13.))
                        .line_height(px(18.)),
                ),
        );

    let elevations = div().flex_row().flex_wrap().gap(px(12.)).children(
        Elevation::ALL.into_iter().enumerate().map(|(idx, level)| {
            let shadows = cx
                .derived(move |r| -> Result<std::rc::Rc<[BoxShadow]>> {
                    let state = r.read(theme.state_signal())?;
                    let context = ResolveContext::new(
                        state.store.theme(),
                        state.store.mode(),
                        &state.style_set,
                    )?;
                    let resolved: Vec<BoxShadow> = level
                        .shadows()
                        .into_iter()
                        .filter_map(|s| s.resolve(&context).ok())
                        .collect();
                    Ok(std::rc::Rc::from(resolved))
                })
                .expect("elevation shadows");
            div()
                .w(px(116.))
                .h(px(64.))
                .p(px(10.))
                .rounded(ShapeScale::Medium.radius())
                .bg(themed(cx, theme, level.surface_token()))
                .text_color(themed(cx, theme, "m3_on_surface"))
                .shadow(shadows)
                .justify_end()
                .child(
                    text(format!("Level {idx} ({}dp)", level.dp().get() as u32))
                        .text_size(px(12.))
                        .line_height(px(16.)),
                )
        }),
    );

    let caption_color = themed(cx, theme, "m3_on_surface_variant");
    let motion_fill = themed(cx, theme, "m3_tertiary_container");
    let motion_bar = |caption: &'static str, scheme: MotionScheme, token: SpringToken| {
        div()
            .flex_row()
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .w(px(156.))
                    .child(label(caption, 12., 16.).text_color(caption_color)),
            )
            .child(
                div()
                    .w(spring_width.clone())
                    .h(px(28.))
                    .rounded(ShapeScale::Full.radius())
                    .bg(motion_fill)
                    .transition(TransitionProperty::Width, token.transition(scheme)),
            )
    };
    let motion = div()
        .gap(px(10.))
        .child(
            Button::new("Toggle spring motion")
                .on_press(move |cx| cx.update(spring_expanded, |v| *v = !*v)),
        )
        .child(motion_bar(
            "Expressive fast spatial",
            MotionScheme::Expressive,
            SpringToken::FastSpatial,
        ))
        .child(motion_bar(
            "Expressive default spatial",
            MotionScheme::Expressive,
            SpringToken::DefaultSpatial,
        ))
        .child(motion_bar(
            "Standard default spatial",
            MotionScheme::Standard,
            SpringToken::DefaultSpatial,
        ));

    let type_scale = div().gap(px(6.)).children(
        [
            TypeRole::HeadlineSmall,
            TypeRole::TitleLarge,
            TypeRole::TitleMedium,
            TypeRole::BodyLarge,
            TypeRole::BodyMedium,
            TypeRole::LabelLarge,
            TypeRole::LabelSmall,
        ]
        .map(|role| {
            let style = role.style();
            div()
                .flex_row()
                .items_baseline()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(120.))
                        .child(label(role.label(), 12., 16.).text_color(caption_color)),
                )
                .child(
                    text(format!(
                        "Solor Material 3 — {}/{} w{}",
                        style.size.get() as u32,
                        style.line_height.get() as u32,
                        style.weight
                    ))
                    .text_size(style.size)
                    .line_height(style.line_height)
                    .font_weight(style.weight)
                    .letter_spacing(style.tracking)
                    .text_color(themed(cx, theme, "m3_on_surface")),
                )
        }),
    );

    let m3_buttons = div()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .child(Button::new("Filled").variant("filled"))
        .child(Button::new("Tonal").variant("tonal"))
        .child(Button::new("Elevated").variant("elevated"))
        .child(Button::new("Outlined").variant("outlined"))
        .child(Button::new("Text").variant("text"))
        .child(Button::new("+ Compose").variant("fab"))
        .child(Button::new("★").variant("icon"))
        .child(
            Button::new("XS")
                .variant("filled")
                .size(solor_widgets::ControlSize::Sm),
        )
        .child(
            Button::new("M")
                .variant("tonal")
                .size(solor_widgets::ControlSize::Lg),
        );

    let m3_filled_input = cx.signal(solor::text::TextInputState::new(""));
    let m3_outlined_input = cx.signal(solor::text::TextInputState::new(""));
    let m3_fields = div()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(12.))
        .child(
            div().w(px(240.)).child(
                TextInput::new(m3_filled_input)
                    .m3_filled()
                    .placeholder("Filled text field"),
            ),
        )
        .child(
            div().w(px(240.)).child(
                TextInput::new(m3_outlined_input)
                    .m3_outlined()
                    .placeholder("Outlined text field"),
            ),
        );

    div()
        .items_stretch()
        .gap(px(16.))
        .p(px(20.))
        .rounded(ShapeScale::Large.radius())
        .bg(themed(cx, theme, "m3_surface"))
        .child(
            label(
                "Material 3 Expressive buttons (press for ripple & shape morph)",
                15.,
                22.,
            )
            .text_color(themed(cx, theme, "m3_on_surface")),
        )
        .child(m3_buttons)
        .child(
            label("Material 3 text fields (Filled & Outlined)", 15., 22.).text_color(themed(
                cx,
                theme,
                "m3_on_surface",
            )),
        )
        .child(m3_fields)
        .child(label("Shape scale & morph", 15., 22.).text_color(themed(
            cx,
            theme,
            "m3_on_surface",
        )))
        .child(shapes)
        .child(
            label("Elevation (tonal + shadow)", 15., 22.).text_color(themed(
                cx,
                theme,
                "m3_on_surface",
            )),
        )
        .child(elevations)
        .child(
            label("Expressive spring motion", 15., 22.).text_color(themed(
                cx,
                theme,
                "m3_on_surface",
            )),
        )
        .child(motion)
        .child(label("Type scale", 15., 22.).text_color(themed(cx, theme, "m3_on_surface")))
        .child(type_scale)
}

/// Design page: selection controls, a widget sampler, and the resolved color tokens.
pub(super) fn page(controls: DesignControls) -> impl IntoElement {
    solor::component(move |cx| {
        let theme = controls.theme;
        let semantic = swatches(cx, theme, &SEMANTIC);
        let page_bg = themed(cx, theme, "canvas");
        let page_fg = themed(cx, theme, "foreground");
        div()
            .items_stretch()
            .p(px(22.))
            .gap(px(18.))
            .bg(page_bg)
            .text_color(page_fg)
            .child(label("Design systems", 40., 52.).letter_spacing(px(-1.6)))
            .child(controls.options(cx))
            .child(sampler(cx, theme, controls.material))
            .child_when(controls.material, move || {
                solor::component(move |cx| {
                    div()
                        .items_stretch()
                        .gap(px(14.))
                        .child(label("Material 3 foundations", 17., 26.))
                        .child(m3_foundations(cx, theme))
                        .child(label("Material 3 color roles", 17., 26.))
                        .child(swatches(cx, theme, &ROLES))
                })
            })
            .child(label("Widget tokens", 17., 26.))
            .child(semantic)
    })
}
