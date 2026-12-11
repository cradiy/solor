//! Design system selection and a widget sampler for comparing design packs.
use std::{cell::RefCell, rc::Rc, task::Waker};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Div, IntoElement, Length, ReadContext, Rgba, SharedString, Signal,
    Styled, TransitionProperty, div,
    platform::{ColorScheme, SystemBarAppearance, SystemBarStyle, WindowHandle},
    px, rgb,
    style::BoxShadow,
    text,
};
use solor_material3::{
    ColorSpec, Elevation, FabMenu, FabMenuItem, LoadingIndicator, M3InputExt,
    Material3DesignPackExt, Material3Theme, MotionScheme, SchemeOptions, SchemeVariant, ShapeScale,
    SpringToken, TypeRole,
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Alert, AlertKind, AppBar, Badge, BadgeContent, BottomSheet, BuiltinIcon, Button, ButtonGroup,
    ButtonGroupItem, Calendar, CalendarDate, CalendarSelection, CalendarSelectionMode,
    CalendarState, Card, Checkbox, DatePicker, DesignPack, Drawer, DrawerSide, FloatingToolbar,
    IconSource, ListItem, NavigationBar, NavigationBarItem, NavigationRail, NavigationRailItem,
    Progress, ProgressShape, RadioGroup, RadioOption, ResolveContext, SearchBar, Segment,
    Segmented, Select, SelectOption, Slider, SplitButton, StyleValue, Switch, Tab, Tabs, Tag,
    TextInput, ThemeMode, ThemeRuntime, ThemeStore, Token, ToolbarItem, WidgetTheme,
    WidgetThemeRuntime, YearMonth,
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
#[derive(Clone)]
pub(super) struct DesignControls {
    theme: ThemeRuntime,
    widget_theme: WidgetThemeRuntime,
    window: Option<WindowHandle>,
    design: Signal<SharedString>,
    mode: Signal<SharedString>,
    variant: Signal<SharedString>,
    contrast: Signal<SharedString>,
    seed: Signal<Rgba>,
    system_accent: Signal<Option<Rgba>>,
    use_system_accent: Signal<bool>,
    material: Signal<bool>,
}

impl DesignControls {
    pub(super) fn new(
        cx: &mut Context<'_>,
        theme: ThemeRuntime,
        widget_theme: WidgetThemeRuntime,
        window: Option<WindowHandle>,
    ) -> Self {
        let initial_dark = window
            .as_ref()
            .and_then(WindowHandle::color_scheme)
            .is_some_and(|scheme| scheme == ColorScheme::Dark);
        let initial_accent = window.as_ref().and_then(WindowHandle::accent_color);
        let design = cx.signal(SharedString::from(DESIGNS[0].0));
        let mode = cx.signal(SharedString::from(if initial_dark {
            "dark"
        } else {
            "light"
        }));
        let material = cx
            .derived(move |r| Ok(r.read(design)?.as_str() == "material3"))
            .expect("material design flag");
        let controls = Self {
            theme,
            widget_theme,
            window,
            design,
            mode,
            variant: cx.signal(SharedString::from(variant_name(SchemeVariant::TonalSpot))),
            contrast: cx.signal(SharedString::from(CONTRASTS[0].0)),
            seed: cx.signal(initial_accent.unwrap_or_else(|| rgb(SEEDS[0]))),
            system_accent: cx.signal(initial_accent),
            use_system_accent: cx.signal(initial_accent.is_some()),
            material,
        };
        if initial_dark {
            let _ = theme.set_mode(cx, "dark");
            let _ = widget_theme.set(cx, NeutralTheme::dark());
        }
        controls.sync_system_bars(initial_dark);
        controls
    }

    fn sync_system_bars(&self, dark: bool) {
        let Some(window) = &self.window else {
            return;
        };
        let style = if dark {
            SystemBarStyle::Light
        } else {
            SystemBarStyle::Dark
        };
        let _ = window.set_system_bar_appearance(SystemBarAppearance {
            status: style,
            navigation: style,
        });
    }

    /// Synchronizes host reduced-motion, light/dark appearance, and dynamic accent color into [`ThemeRuntime`].
    pub(super) fn bind_window(&self, cx: &mut Context<'_>, window: &WindowHandle) {
        #[derive(Default)]
        struct HostSync {
            reduced: bool,
            scheme: Option<ColorScheme>,
            accent: Option<Rgba>,
            motion_dirty: bool,
            scheme_dirty: bool,
            accent_dirty: bool,
            waker: Option<Waker>,
        }

        let initial_motion = window.prefers_reduced_motion();
        let initial_scheme = window.color_scheme();
        let initial_accent = window.accent_color();
        let _ = self.theme.set_reduced_motion(cx, initial_motion);
        let _ = self.widget_theme.set_reduced_motion(cx, initial_motion);
        let sync = Rc::new(RefCell::new(HostSync {
            reduced: initial_motion,
            scheme: initial_scheme,
            accent: initial_accent,
            motion_dirty: false,
            scheme_dirty: false,
            accent_dirty: false,
            waker: None,
        }));

        let observed_motion = Rc::clone(&sync);
        window
            .observe_reduced_motion(move |reduced| {
                let mut state = observed_motion.borrow_mut();
                if state.reduced != reduced {
                    state.reduced = reduced;
                    state.motion_dirty = true;
                    if let Some(waker) = state.waker.take() {
                        waker.wake();
                    }
                }
            })
            .bind_to(cx);

        let observed_scheme = Rc::clone(&sync);
        window
            .observe_color_scheme(move |scheme| {
                let mut state = observed_scheme.borrow_mut();
                if state.scheme != scheme {
                    state.scheme = scheme;
                    state.scheme_dirty = true;
                    if let Some(waker) = state.waker.take() {
                        waker.wake();
                    }
                }
            })
            .bind_to(cx);

        let observed_accent = Rc::clone(&sync);
        window
            .observe_accent_color(move |accent| {
                let mut state = observed_accent.borrow_mut();
                if state.accent != accent {
                    state.accent = accent;
                    state.accent_dirty = true;
                    if let Some(waker) = state.waker.take() {
                        waker.wake();
                    }
                }
            })
            .bind_to(cx);

        let controls = self.clone();
        let state_sig = self.theme.state_signal();
        let widget_state_sig = self.widget_theme.state_signal();
        cx.spawn(move |async_cx| async move {
            let mut current_motion = initial_motion;
            loop {
                let (motion_update, scheme_update, accent_update) =
                    std::future::poll_fn(|task_cx| {
                        let mut state = sync.borrow_mut();
                        if state.motion_dirty || state.scheme_dirty || state.accent_dirty {
                            let m = state.motion_dirty.then_some(state.reduced);
                            let s = state.scheme_dirty.then_some(state.scheme);
                            let a = state.accent_dirty.then_some(state.accent);
                            state.motion_dirty = false;
                            state.scheme_dirty = false;
                            state.accent_dirty = false;
                            std::task::Poll::Ready((m, s, a))
                        } else {
                            state.waker = Some(task_cx.waker().clone());
                            std::task::Poll::Pending
                        }
                    })
                    .await;
                if let Some(next_motion) = motion_update
                    && next_motion != current_motion
                {
                    current_motion = next_motion;
                    async_cx.update_in_place(state_sig, |s| s.reduced_motion = current_motion)?;
                    async_cx.update_in_place(widget_state_sig, |s| {
                        s.reduced_motion = current_motion;
                    })?;
                }
                if let Some(Some(scheme)) = scheme_update {
                    let mode_str = match scheme {
                        ColorScheme::Light => "light",
                        ColorScheme::Dark => "dark",
                    };
                    async_cx.set(controls.mode, SharedString::from(mode_str))?;
                    controls.apply_async(&async_cx)?;
                }
                if let Some(next_accent) = accent_update {
                    async_cx.set(controls.system_accent, next_accent)?;
                    if let Some(color) = next_accent
                        && async_cx.read(controls.use_system_accent, |v| *v)?
                    {
                        async_cx.set(controls.seed, color)?;
                        if async_cx.read(controls.material, |v| *v)? {
                            controls.apply_async(&async_cx)?;
                        }
                    }
                }
            }
        });
    }

    fn build_scheme_options(variant: &str, contrast: &str, seed: Rgba) -> SchemeOptions {
        SchemeOptions {
            seed,
            variant: SchemeVariant::ALL
                .into_iter()
                .find(|v| variant_name(*v) == variant)
                .unwrap_or_default(),
            contrast: CONTRASTS
                .iter()
                .find(|(name, _)| *name == contrast)
                .map_or(0.0, |(_, level)| *level),
            spec: ColorSpec::Spec2025,
        }
    }

    fn build_pack(design: &str, variant: &str, contrast: &str, seed: Rgba) -> DesignPack {
        if design != "material3" {
            return DesignPack::neutral();
        }
        DesignPack::material3(Self::build_scheme_options(variant, contrast, seed))
    }

    fn build_widget_theme(
        design: &str,
        variant: &str,
        contrast: &str,
        seed: Rgba,
        mode: ThemeMode,
    ) -> Rc<dyn WidgetTheme> {
        if design == "material3" {
            Rc::new(Material3Theme::new(
                Self::build_scheme_options(variant, contrast, seed),
                mode,
            ))
        } else {
            Rc::new(NeutralTheme::new(mode))
        }
    }

    fn apply(&self, cx: &mut Context<'_>) -> Result<()> {
        let design = cx.read(self.design)?.clone();
        let variant = cx.read(self.variant)?.clone();
        let contrast = cx.read(self.contrast)?.clone();
        let seed = *cx.read(self.seed)?;
        let mode = cx.read(self.mode)?.to_string();
        let is_dark = mode == "dark";
        let theme_mode = if is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };

        let pack = Self::build_pack(design.as_str(), variant.as_str(), contrast.as_str(), seed);
        self.theme.apply_design(cx, pack)?;
        self.theme.set_mode(cx, mode)?;
        let next_widget_theme = Self::build_widget_theme(
            design.as_str(),
            variant.as_str(),
            contrast.as_str(),
            seed,
            theme_mode,
        );
        self.widget_theme.set_rc(cx, next_widget_theme)?;
        self.sync_system_bars(is_dark);
        Ok(())
    }

    fn apply_async(&self, async_cx: &solor::AsyncContext) -> Result<()> {
        let design = async_cx.read(self.design, |v| v.clone())?;
        let variant = async_cx.read(self.variant, |v| v.clone())?;
        let contrast = async_cx.read(self.contrast, |v| v.clone())?;
        let seed = async_cx.read(self.seed, |v| *v)?;
        let mode = async_cx.read(self.mode, |v| v.clone())?;
        let is_dark = mode.as_str() == "dark";
        let theme_mode = if is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };

        let pack = Self::build_pack(design.as_str(), variant.as_str(), contrast.as_str(), seed);
        pack.validate()?;
        let store = ThemeStore::new(pack.theme, mode.as_str())?;
        let state_sig = self.theme.state_signal();
        async_cx.update_in_place(state_sig, |s| {
            s.store = Rc::new(store);
            s.styles = Rc::new(pack.styles);
            s.style_set = pack.style_set;
            s.revision = s.revision.wrapping_add(1);
        })?;
        let next_widget_theme = Self::build_widget_theme(
            design.as_str(),
            variant.as_str(),
            contrast.as_str(),
            seed,
            theme_mode,
        );
        let widget_state_sig = self.widget_theme.state_signal();
        async_cx.update_in_place(widget_state_sig, |s| {
            s.theme = next_widget_theme;
            s.revision = s.revision.wrapping_add(1);
        })?;
        self.sync_system_bars(is_dark);
        Ok(())
    }

    /// Compact design switch for the gallery header.
    pub(super) fn switch(&self) -> impl IntoElement + use<> {
        let controls = self.clone();
        div().w(px(208.)).child(
            Segmented::new(
                DESIGNS.map(|(id, name)| Segment::new(id, name)),
                self.design,
            )
            .full_width(true)
            .on_change(move |_, cx| controls.apply(cx)),
        )
    }

    fn options(&self, cx: &mut Context<'_>, compact: bool) -> Div {
        let caption_color = themed(cx, self.theme, "foreground_secondary");
        let mode_controls = self.clone();
        let mode = Segmented::new(
            [("light", "Light"), ("dark", "Dark")].map(|(id, name)| Segment::new(id, name)),
            self.mode,
        )
        .full_width(compact)
        .on_change(move |_, cx| mode_controls.apply(cx));
        let variant_controls = self.clone();
        let variant = Select::new(
            self.variant,
            SchemeVariant::ALL
                .map(|v| SelectOption::new(variant_name(v), variant_name(v)))
                .to_vec(),
        )
        .disabled(solor::style::Property::from_signal(self.material, |m| !*m))
        .on_change(move |_, cx| variant_controls.apply(cx));
        let contrast_controls = self.clone();
        let contrast = Segmented::new(
            CONTRASTS.map(|(name, _)| Segment::new(name, name)),
            self.contrast,
        )
        .full_width(compact)
        .disabled(solor::style::Property::from_signal(self.material, |m| !*m))
        .on_change(move |_, cx| contrast_controls.apply(cx));
        let has_dynamic = cx
            .derived({
                let accent = self.system_accent;
                move |r| Ok(r.read(accent)?.is_some())
            })
            .expect("dynamic accent flag");
        let dynamic_color = cx
            .derived({
                let accent = self.system_accent;
                move |r| Ok(r.read(accent)?.unwrap_or_else(|| rgb(SEEDS[0])))
            })
            .expect("dynamic accent color");
        let dynamic_controls = self.clone();
        let dynamic_border = themed(cx, self.theme, "edge_strong");
        let dynamic_fg = themed(cx, self.theme, "foreground");
        let dynamic_bg = themed(cx, self.theme, "surface");
        let seeds = div()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(px(6.))
            .child_when(has_dynamic, move || {
                let controls = dynamic_controls.clone();
                div()
                    .flex_row()
                    .items_center()
                    .gap(px(6.))
                    .h(px(28.))
                    .px(px(10.))
                    .rounded(px(14.))
                    .bg(dynamic_bg)
                    .border(px(1.))
                    .border_color(dynamic_border)
                    .cursor_pointer()
                    .on_click(move |cx| {
                        if let Some(color) = *cx.read(controls.system_accent)? {
                            cx.set(controls.use_system_accent, true)?;
                            cx.set(controls.seed, color)?;
                            if !*cx.read(controls.material)? {
                                cx.set(controls.design, SharedString::from("material3"))?;
                            }
                            controls.apply(cx)?;
                        }
                        Ok(())
                    })
                    .child(div().size(px(14.)).rounded(px(7.)).bg(dynamic_color))
                    .child(label("Dynamic", 12., 16.).text_color(dynamic_fg))
            })
            .children(SEEDS.map(|seed| {
                let color = rgb(seed);
                let controls = self.clone();
                div()
                    .size(px(26.))
                    .rounded(px(13.))
                    .bg(color)
                    .cursor_pointer()
                    .on_click(move |cx| {
                        cx.set(controls.use_system_accent, false)?;
                        cx.set(controls.seed, color)?;
                        if *cx.read(controls.material)? {
                            controls.apply(cx)?;
                        }
                        Ok(())
                    })
            }));
        let design_control: Div = if compact {
            let controls = self.clone();
            div().w_full().child(
                Segmented::new(
                    DESIGNS.map(|(id, name)| Segment::new(id, name)),
                    self.design,
                )
                .full_width(true)
                .on_change(move |_, cx| controls.apply(cx)),
            )
        } else {
            div().child(self.switch())
        };
        let mode_wrap = if compact {
            div().w_full().child(mode)
        } else {
            div().child(mode)
        };
        let contrast_wrap = if compact {
            div().w_full().child(contrast)
        } else {
            div().child(contrast)
        };
        let variant_wrap = if compact {
            div().w_full().child(variant.full_width())
        } else {
            div().w(px(150.)).child(variant)
        };
        let mut group = if compact {
            div().flex_col().items_stretch().gap(px(12.))
        } else {
            div().flex_row().flex_wrap().items_center().gap(px(18.))
        };
        group = group
            .child(field("Design", caption_color, design_control))
            .child(field("Mode", caption_color, mode_wrap))
            .child(field("Scheme", caption_color, variant_wrap))
            .child(field("Contrast", caption_color, contrast_wrap))
            .child(field("Seed", caption_color, seeds));
        group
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

pub(super) fn themed_color(
    cx: &mut Context<'_>,
    theme: ThemeRuntime,
    token: &'static str,
) -> Signal<Rgba> {
    themed(cx, theme, token)
}

fn themed(cx: &mut Context<'_>, theme: ThemeRuntime, token: &'static str) -> Signal<Rgba> {
    cx.derived(move |r| resolve(r, theme, token))
        .expect("themed color")
}

fn swatches(
    cx: &mut Context<'_>,
    theme: ThemeRuntime,
    pairs: &[(&'static str, &'static str)],
    compact: bool,
) -> Div {
    let tile_w = if compact { px(164.) } else { px(168.) };
    div()
        .flex_row()
        .flex_wrap()
        .gap(px(8.))
        .children(pairs.iter().map(|&(fill, ink)| {
            div()
                .w(tile_w)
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

fn row(
    caption: &'static str,
    color: Signal<Rgba>,
    content: impl IntoElement,
    compact: bool,
) -> Div {
    if compact {
        div()
            .flex_col()
            .items_stretch()
            .gap(px(8.))
            .child(label(caption, 13., 18.).text_color(color))
            .child(div().w_full().min_w(px(0.)).items_stretch().child(content))
    } else {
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
}

fn sampler(
    cx: &mut Context<'_>,
    theme: ThemeRuntime,
    material: Signal<bool>,
    compact: bool,
) -> Div {
    let caption_color = themed(cx, theme, "foreground_secondary");
    let name = cx.signal(solor::text::TextInputState::new(""));
    let email = cx.signal(solor::text::TextInputState::new(""));
    let fruit = cx.signal(Some(SharedString::from("apple")));
    let sample_today = CalendarDate::from_ymd(2026, 6, 18).expect("sample today");
    let picker_date = CalendarState::for_date(
        cx,
        CalendarDate::from_ymd(2026, 6, 15).expect("sample date"),
    );
    let schedule_calendar = CalendarState::new(cx, YearMonth::new(2026, 6).expect("sample month"));
    let _ = schedule_calendar.set_selection(
        cx,
        CalendarSelection::Range {
            start: CalendarDate::from_ymd(2026, 6, 10).expect("range start"),
            end: Some(CalendarDate::from_ymd(2026, 6, 14).expect("range end")),
        },
    );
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
    let inputs = {
        let mut row = if compact {
            div().flex_col().items_stretch().gap(px(12.))
        } else {
            div().flex_row().flex_wrap().items_end().gap(px(12.))
        };
        let ws = TextInput::new(name)
            .label("Workspace")
            .placeholder("solor-app");
        let em = TextInput::new(email)
            .variant("outlined")
            .label("Email")
            .placeholder("you@example.com");
        let sel = Select::new(
            fruit,
            vec![
                SelectOption::new("apple", "Apple"),
                SelectOption::new("pear", "Pear"),
                SelectOption::new("plum", "Plum"),
            ],
        );
        let picker = DatePicker::new(picker_date)
            .today(sample_today)
            .placeholder("Release date")
            .show_today_button(true);
        if compact {
            row = row
                .child(ws.full_width(true))
                .child(em.full_width(true))
                .child(sel.full_width())
                .child(picker);
        } else {
            row = row
                .child(div().w(px(220.)).child(ws))
                .child(div().w(px(220.)).child(em))
                .child(div().w(px(180.)).child(sel))
                .child(div().w(px(220.)).child(picker));
        }
        row
    };
    let schedule = {
        let mut cal = Calendar::new(schedule_calendar)
            .selection_mode(CalendarSelectionMode::Range)
            .today(sample_today)
            .show_today_button(true)
            .show_clear_button(true);
        if compact {
            cal = cal.variant("compact");
        }
        div().self_start().child(cal)
    };
    let selection = div()
        .flex_row()
        .flex_wrap()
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
    let range_box = |el: solor::AnyElement| {
        if compact {
            div().w_full().max_w(px(300.)).child(el)
        } else {
            div().w(px(220.)).child(el)
        }
    };
    let prog_box = |el: solor::AnyElement| {
        if compact {
            div().w_full().max_w(px(300.)).child(el)
        } else {
            div().w(px(180.)).child(el)
        }
    };
    let ranges = div()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(px(16.))
        .child(range_box(Slider::new(volume).into_element()))
        .child(range_box(
            Slider::new(playback)
                .wavy(true)
                .wavy_animated(wavy_playing)
                .into_element(),
        ))
        .child(prog_box(Progress::new(0.62).into_element()))
        .child(prog_box(
            Progress::new(0.62)
                .shape(ProgressShape::Wavy)
                .animated(wavy_playing)
                .into_element(),
        ))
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
        .gap(px(14.))
        .child(Tabs::new(
            [
                Tab::new("overview", "Overview"),
                Tab::new("activity", "Activity"),
                Tab::new("settings", "Settings"),
            ],
            tab,
        ))
        .child(
            Segmented::new(
                ["Day", "Week", "Month"].map(|v| Segment::new(v, v)),
                density,
            )
            .full_width(compact),
        );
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
    let drawer_open = cx.signal(false);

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

    let media_card = Card::new()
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
                        .on_press(move |cx| cx.update(media_playing, |v| *v = !*v)),
                )
                .child(
                    div().flex_1().min_w(px(100.)).child(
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
                        ButtonGroupItem::new(SharedString::from("1x"), "1x"),
                        ButtonGroupItem::new(SharedString::from("1.5x"), "1.5x"),
                        ButtonGroupItem::new(SharedString::from("2x"), "2x"),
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
        );

    let inspector_card = Card::new()
        .variant("filled")
        .title("Canvas inspector")
        .subtitle(tool_status)
        .child(div().self_start().child(FloatingToolbar::new(
            active_tool,
            [
                ToolbarItem::new(SharedString::from("draw"), "Draw"),
                ToolbarItem::new(SharedString::from("crop"), "Crop"),
                ToolbarItem::new(SharedString::from("layers"), "Layers"),
                ToolbarItem::new(SharedString::from("tune"), "Tune"),
            ],
        )))
        .child(
            div().pt(px(4.)).child(
                Progress::new(0.62)
                    .shape(ProgressShape::Wavy)
                    .animated(media_playing),
            ),
        );

    let recent_card = Card::new()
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
        );

    let nav_bar = NavigationBar::new(
        active_section,
        [
            NavigationBarItem::new(SharedString::from("explore"), "Explore")
                .icon(IconSource::builtin(BuiltinIcon::Search)),
            NavigationBarItem::new(SharedString::from("media"), "Media")
                .icon(IconSource::builtin(BuiltinIcon::Calendar)),
            NavigationBarItem::new(SharedString::from("library"), "Library")
                .icon(IconSource::builtin(BuiltinIcon::CircleCheck)),
        ],
    );

    let main_pane = if compact {
        div()
            .flex_col()
            .w_full()
            .min_w(px(0.))
            .items_stretch()
            .gap(px(12.))
            .child(
                AppBar::new("Workspace")
                    .scrolled(app_bar_scrolled)
                    .leading(
                        Button::new("Menu")
                            .variant("text")
                            .size(solor_widgets::ControlSize::Sm)
                            .on_press(move |cx| cx.set(drawer_open, true)),
                    )
                    .action(
                        Button::new("Sheet")
                            .variant("primary")
                            .size(solor_widgets::ControlSize::Sm)
                            .on_press(move |cx| cx.set(sheet_open, true)),
                    ),
            )
            .child(SearchBar::new(search_state).placeholder("Filter workspace..."))
            .child(media_card)
            .child(inspector_card)
            .child(recent_card)
            .child(div().w_full().child(nav_bar))
    } else {
        div()
            .flex_col()
            .flex_1()
            .min_w(px(0.))
            .items_stretch()
            .gap(px(14.))
            .child(
                AppBar::new("Solor Workspace")
                    .scrolled(app_bar_scrolled)
                    .leading(
                        Button::new("Menu")
                            .variant("text")
                            .size(solor_widgets::ControlSize::Sm)
                            .on_press(move |cx| cx.set(drawer_open, true)),
                    )
                    .action(
                        div()
                            .w(px(240.))
                            .items_stretch()
                            .child(SearchBar::new(search_state).placeholder("Filter workspace...")),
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
                    .child(div().flex_1().min_w(px(300.)).child(media_card))
                    .child(div().w(px(340.)).child(inspector_card)),
            )
            .child(recent_card)
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(div().w(px(340.)).child(nav_bar)),
            )
    };

    let mut workspace_scenario = div()
        .relative()
        .items_stretch()
        .gap(px(if compact { 12. } else { 16. }))
        .p(px(if compact { 12. } else { 16. }))
        .rounded(px(20.))
        .bg(themed(cx, theme, "canvas"))
        .border(px(1.))
        .border_color(themed(cx, theme, "edge"));
    if compact {
        workspace_scenario = workspace_scenario.flex_col();
    } else {
        workspace_scenario = workspace_scenario.flex_row().child(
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
        );
    }
    let fab_bottom = if compact { px(98.) } else { px(20.) };
    let fab_right = if compact { px(14.) } else { px(20.) };
    let workspace_scenario = workspace_scenario
        .child(main_pane)
        .child_when(material, move || {
            div()
                .absolute()
                .right(fab_right)
                .bottom(fab_bottom)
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
            Drawer::new(drawer_open)
                .side(DrawerSide::Left)
                .extent(px(300.))
                .title("Workspace navigation")
                .description("Swipe left or press Back to dismiss.")
                .body(move || {
                    div()
                        .flex_col()
                        .items_stretch()
                        .gap(px(6.))
                        .child(
                            ListItem::new("Explore")
                                .supporting("Browse tokens, components, and previews")
                                .on_press(move |cx| {
                                    cx.set(active_section, SharedString::from("explore"))?;
                                    cx.set(drawer_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Media")
                                .supporting("Inspect wavy playback progress and scrubbers")
                                .on_press(move |cx| {
                                    cx.set(active_section, SharedString::from("media"))?;
                                    cx.set(drawer_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Library")
                                .supporting("Review saved themes and recent files")
                                .on_press(move |cx| {
                                    cx.set(active_section, SharedString::from("library"))?;
                                    cx.set(drawer_open, false)
                                }),
                        )
                })
                .footer(move || {
                    Button::new("Close")
                        .variant("secondary")
                        .on_press(move |cx| cx.set(drawer_open, false))
                }),
        )
        .child(
            BottomSheet::new(sheet_open)
                .title("Workspace quick actions")
                .description(
                    "Drag up to expand full screen, scroll items, or pull down to dismiss.",
                )
                .expandable(true)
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
                        .gap(px(6.))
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
                        .child(
                            ListItem::new("Jump to Explore section")
                                .supporting("Activates the Explore destination in navigation")
                                .leading(action_badge(cx, BuiltinIcon::Search))
                                .on_press(move |cx| {
                                    cx.set(active_section, SharedString::from("explore"))?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Jump to Media section")
                                .supporting("Activates the Media destination in navigation")
                                .leading(action_badge(cx, BuiltinIcon::Calendar))
                                .on_press(move |cx| {
                                    cx.set(active_section, SharedString::from("media"))?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Jump to Library section")
                                .supporting("Activates the Library destination in navigation")
                                .leading(action_badge(cx, BuiltinIcon::CircleCheck))
                                .on_press(move |cx| {
                                    cx.set(active_section, SharedString::from("library"))?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Activate Draw tool")
                                .supporting("Selects Draw inside the canvas floating toolbar")
                                .leading(action_badge(cx, BuiltinIcon::Plus))
                                .on_press(move |cx| {
                                    cx.set(active_tool, SharedString::from("draw"))?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Activate Crop tool")
                                .supporting("Selects Crop inside the canvas floating toolbar")
                                .leading(action_badge(cx, BuiltinIcon::Plus))
                                .on_press(move |cx| {
                                    cx.set(active_tool, SharedString::from("crop"))?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Activate Layers tool")
                                .supporting("Selects Layers inside the canvas floating toolbar")
                                .leading(action_badge(cx, BuiltinIcon::Plus))
                                .on_press(move |cx| {
                                    cx.set(active_tool, SharedString::from("layers"))?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Activate Tune tool")
                                .supporting("Selects Tune inside the canvas floating toolbar")
                                .leading(action_badge(cx, BuiltinIcon::Plus))
                                .on_press(move |cx| {
                                    cx.set(active_tool, SharedString::from("tune"))?;
                                    cx.set(sheet_open, false)
                                }),
                        )
                        .child(
                            ListItem::new("Clear workspace filter")
                                .supporting("Resets the live SearchBar query to show all files")
                                .leading(action_badge(cx, BuiltinIcon::Search))
                                .on_press(move |cx| {
                                    cx.update_in_place(search_state, |s| {
                                        s.edit_transaction(|s| {
                                            s.select_all();
                                            s.commit("");
                                        });
                                    })?;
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

    let alerts_wrap = if compact {
        div().w_full().items_stretch().child(alerts)
    } else {
        div().w(px(420.)).items_stretch().child(alerts)
    };
    div()
        .items_stretch()
        .gap(px(16.))
        .p(px(if compact { 14. } else { 20. }))
        .rounded(px(16.))
        .bg(themed(cx, theme, "surface"))
        .text_color(themed(cx, theme, "foreground"))
        .child(workspace_scenario)
        .child(row("Buttons", caption_color, buttons, compact))
        .child(row("Button groups", caption_color, button_groups, compact))
        .child(row("Inputs", caption_color, inputs, compact))
        .child(row("Calendar", caption_color, schedule, compact))
        .child(row("Selection", caption_color, selection, compact))
        .child(row("Ranges", caption_color, ranges, compact))
        .child(row("Navigation", caption_color, navigation, compact))
        .child(row("Labels", caption_color, labels, compact))
        .child(row("Alerts", caption_color, alerts_wrap, compact))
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

fn m3_foundations(cx: &mut Context<'_>, theme: ThemeRuntime, compact: bool) -> Div {
    let morphed = cx.signal(false);
    let morph_radius = solor::style::Property::from_signal(morphed, |active| {
        AbsoluteLength::from(if *active {
            ShapeScale::Small.radius()
        } else {
            ShapeScale::Full.radius()
        })
    });
    let spring_expanded = cx.signal(false);
    let expanded_w = if compact { 240.0 } else { 280.0 };
    let collapsed_w = if compact { 68.0 } else { 88.0 };
    let spring_width = solor::style::Property::from_signal(spring_expanded, move |expanded| {
        Length::from(px(if *expanded { expanded_w } else { collapsed_w }))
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
        let bar = div()
            .w(spring_width.clone())
            .h(px(28.))
            .rounded(ShapeScale::Full.radius())
            .bg(motion_fill)
            .transition(TransitionProperty::Width, token.transition(scheme));
        if compact {
            div()
                .flex_col()
                .items_start()
                .gap(px(4.))
                .child(label(caption, 12., 16.).text_color(caption_color))
                .child(bar)
        } else {
            div()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .w(px(156.))
                        .child(label(caption, 12., 16.).text_color(caption_color)),
                )
                .child(bar)
        }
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
            let specimen = text(format!(
                "Solor Material 3 — {}/{} w{}",
                style.size.get() as u32,
                style.line_height.get() as u32,
                style.weight
            ))
            .text_size(style.size)
            .line_height(style.line_height)
            .font_weight(style.weight)
            .letter_spacing(style.tracking)
            .text_color(themed(cx, theme, "m3_on_surface"));
            if compact {
                div()
                    .flex_col()
                    .items_stretch()
                    .gap(px(2.))
                    .child(label(role.label(), 12., 16.).text_color(caption_color))
                    .child(specimen)
            } else {
                div()
                    .flex_row()
                    .items_baseline()
                    .gap(px(12.))
                    .child(
                        div()
                            .w(px(120.))
                            .child(label(role.label(), 12., 16.).text_color(caption_color)),
                    )
                    .child(specimen)
            }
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
    let m3_fields = if compact {
        div()
            .flex_col()
            .items_stretch()
            .gap(px(12.))
            .child(
                TextInput::new(m3_filled_input)
                    .m3_filled()
                    .full_width(true)
                    .placeholder("Filled text field"),
            )
            .child(
                TextInput::new(m3_outlined_input)
                    .m3_outlined()
                    .full_width(true)
                    .placeholder("Outlined text field"),
            )
    } else {
        div()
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
            )
    };

    let m3_heading = |cx: &mut Context<'_>, title: &'static str| {
        text(title)
            .text_size(px(15.))
            .line_height(px(22.))
            .text_color(themed(cx, theme, "m3_on_surface"))
    };

    div()
        .items_stretch()
        .gap(px(16.))
        .p(px(20.))
        .rounded(ShapeScale::Large.radius())
        .bg(themed(cx, theme, "m3_surface"))
        .child(m3_heading(
            cx,
            "Material 3 Expressive buttons (press for ripple & shape morph)",
        ))
        .child(m3_buttons)
        .child(m3_heading(cx, "Material 3 text fields (Filled & Outlined)"))
        .child(m3_fields)
        .child(m3_heading(cx, "Shape scale & morph"))
        .child(shapes)
        .child(m3_heading(cx, "Elevation (tonal + shadow)"))
        .child(elevations)
        .child(m3_heading(cx, "Expressive spring motion"))
        .child(motion)
        .child(m3_heading(cx, "Type scale"))
        .child(type_scale)
}

/// Design page: selection controls, a widget sampler, and the resolved color tokens.
pub(super) fn page(controls: DesignControls, compact: bool) -> impl IntoElement {
    solor::component(move |cx| {
        let theme = controls.theme;
        let semantic = swatches(cx, theme, &SEMANTIC, compact);
        let page_bg = themed(cx, theme, "canvas");
        let page_fg = themed(cx, theme, "foreground");
        div()
            .items_stretch()
            .p(px(if compact { 14. } else { 22. }))
            .gap(px(if compact { 14. } else { 18. }))
            .bg(page_bg)
            .text_color(page_fg)
            .child(
                label(
                    "Design systems",
                    if compact { 32. } else { 40. },
                    if compact { 42. } else { 52. },
                )
                .letter_spacing(px(-1.4)),
            )
            .child(controls.options(cx, compact))
            .child(sampler(cx, theme, controls.material, compact))
            .child_when(controls.material, move || {
                solor::component(move |cx| {
                    div()
                        .items_stretch()
                        .gap(px(14.))
                        .child(label("Material 3 foundations", 17., 26.))
                        .child(m3_foundations(cx, theme, compact))
                        .child(label("Material 3 color roles", 17., 26.))
                        .child(swatches(cx, theme, &ROLES, compact))
                })
            })
            .child(label("Widget tokens", 17., 26.))
            .child(semantic)
    })
}
