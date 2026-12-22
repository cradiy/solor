//! Design system selection and a widget sampler for comparing design packs.
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    task::Waker,
};

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Div, IntoElement, Length, ReadContext, Rgba, SharedString, Signal,
    SnapshotTransition, Styled, TransitionProperty, div,
    keyboard::{Key, Modifier},
    platform::{ColorScheme, SystemBarAppearance, SystemBarStyle, WindowHandle},
    px, rgb,
    style::BoxShadow,
    text,
};
use solor_effects::TransitionPreset;
use solor_liquid_glass::LiquidGlassTheme;
use solor_material3::{
    ColorSpec, Elevation, FabMenu, FabMenuItem, LoadingIndicator, M3ColorRoles, M3InputExt,
    Material3Theme, MotionScheme, SchemeOptions, SchemeVariant, ShapeScale, SpringToken, TypeRole,
    resolve_color_roles,
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Alert, AlertKind, AlphaSlider, AppBar, AreaChart, AreaStackMode, Badge, BadgeContent, BarChart,
    BarLayout, BarOrientation, BarSeries, BottomSheet, BuiltinIcon, Button, ButtonGroup,
    ButtonGroupItem, Calendar, CalendarDate, CalendarSelection, CalendarSelectionMode,
    CalendarState, Card, ChartAxisConfig, ChartGridConfig, ChartLegendPosition, ChartPoint,
    ChartReferenceLine, ChartSeries, ChartStream, ChartViewportState, Checkbox, ColorPicker,
    ColorPickerState, ColorPickerTrigger, Combobox, ComboboxOption, CommandItem, CommandPalette,
    ControlSize, CurveMode, DatePicker, DonutChart, Drawer, DrawerSide, FloatingToolbar,
    IconSource, LineChart, ListItem, NavigationBar, NavigationBarItem, NavigationRail,
    NavigationRailItem, NumberInput, PieSlice, Progress, ProgressShape, RadioGroup, RadioOption,
    ReorderState, ReorderableList, ScatterChart, ScatterMarkerShape, ScatterPoint, ScatterSeries,
    SearchBar, Segment, Segmented, Select, SelectOption, Slider, Sparkline, SparklineKind,
    SplitButton, Switch, Tab, TabItem, TabStrip, Table, TableAlign, TableColumn, TableRow,
    TableSort, Tabs, Tag, TagsInput, TagsInputState, TextInput, TextSelectionHandle, TextView,
    ThemeMode, ThemePalette, ToolbarItem, TreeCheckMode, TreeNode, TreeView, WidgetTheme,
    WidgetThemeRuntime, YearMonth, apply_reorder,
};

use crate::label;

const DESIGNS: [(&str, &str); 3] = [
    ("neutral", "Neutral"),
    ("material3", "Material 3"),
    ("liquid_glass", "Liquid Glass"),
];
const SEEDS: [u32; 6] = [0x6750a4, 0x0b57d0, 0x146c2e, 0xb3261e, 0x8c4f00, 0x006a6a];
const CONTRASTS: [(&str, f32); 3] = [("Standard", 0.0), ("Medium", 0.5), ("High", 1.0)];
const TRANSITIONS: [(&str, &str, TransitionPreset); 7] = [
    (
        "circular",
        "Circular reveal",
        TransitionPreset::CircularReveal,
    ),
    ("wave", "Wave reveal", TransitionPreset::WaveReveal),
    ("portal", "Portal zoom", TransitionPreset::PortalZoom),
    ("blinds", "Blinds wipe", TransitionPreset::BlindsWipe),
    (
        "wipe",
        "Directional wipe",
        TransitionPreset::DirectionalWipe,
    ),
    ("fade", "Cross-fade", TransitionPreset::CrossFade),
    ("instant", "Instant", TransitionPreset::Instant),
];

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
    widget_theme: WidgetThemeRuntime,
    roles: Signal<M3ColorRoles>,
    window: Option<WindowHandle>,
    transition: SnapshotTransition,
    transition_origin: Rc<Cell<[f32; 2]>>,
    transition_preset: Signal<SharedString>,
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
        widget_theme: WidgetThemeRuntime,
        window: Option<WindowHandle>,
        transition: SnapshotTransition,
        transition_origin: Rc<Cell<[f32; 2]>>,
    ) -> Self {
        let initial_dark = window
            .as_ref()
            .and_then(WindowHandle::color_scheme)
            .is_some_and(|scheme| scheme == ColorScheme::Dark);
        let initial_accent = window.as_ref().and_then(WindowHandle::accent_color);
        let initial_seed = initial_accent.unwrap_or_else(|| rgb(SEEDS[0]));
        let initial_variant = variant_name(SchemeVariant::TonalSpot);
        let initial_contrast = CONTRASTS[0].0;
        let design = cx.signal(SharedString::from(DESIGNS[0].0));
        let mode = cx.signal(SharedString::from(if initial_dark {
            "dark"
        } else {
            "light"
        }));
        let material = cx
            .derived(move |r| Ok(r.read(design)?.as_str() == "material3"))
            .expect("material design flag");
        let roles = cx.signal(resolve_color_roles(
            &Self::build_scheme_options(initial_variant, initial_contrast, initial_seed),
            initial_dark,
        ));
        let controls = Self {
            widget_theme,
            roles,
            window,
            transition,
            transition_origin,
            transition_preset: cx.signal(SharedString::from(TRANSITIONS[0].0)),
            design,
            mode,
            variant: cx.signal(SharedString::from(initial_variant)),
            contrast: cx.signal(SharedString::from(initial_contrast)),
            seed: cx.signal(initial_seed),
            system_accent: cx.signal(initial_accent),
            use_system_accent: cx.signal(initial_accent.is_some()),
            material,
        };
        if initial_dark {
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

    /// Synchronizes host reduced-motion, light/dark appearance, and dynamic accent color into [`WidgetThemeRuntime`].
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
                        if async_cx.read(controls.design, |v| v.as_str() != "neutral")? {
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

    fn build_widget_theme(
        design: &str,
        options: SchemeOptions,
        mode: ThemeMode,
    ) -> Rc<dyn WidgetTheme> {
        match design {
            "material3" => Rc::new(Material3Theme::new(options, mode)),
            "liquid_glass" => Rc::new(LiquidGlassTheme::new(mode).with_accent(options.seed)),
            _ => Rc::new(NeutralTheme::new(mode)),
        }
    }

    fn selected_preset(id: &str) -> TransitionPreset {
        TRANSITIONS
            .iter()
            .find(|(key, _, _)| *key == id)
            .map_or(TransitionPreset::CircularReveal, |(_, _, preset)| *preset)
    }

    fn apply_now(&self, cx: &mut Context<'_>) -> Result<()> {
        let design = cx.read(self.design)?.clone();
        let variant = cx.read(self.variant)?.clone();
        let contrast = cx.read(self.contrast)?.clone();
        let seed = *cx.read(self.seed)?;
        let is_dark = cx.read(self.mode)?.as_str() == "dark";
        let theme_mode = if is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };

        let options = Self::build_scheme_options(variant.as_str(), contrast.as_str(), seed);
        cx.set(self.roles, resolve_color_roles(&options, is_dark))?;
        let next_widget_theme = Self::build_widget_theme(design.as_str(), options, theme_mode);
        self.widget_theme.set_rc(cx, next_widget_theme)?;
        self.sync_system_bars(is_dark);
        Ok(())
    }

    fn apply(&self, cx: &mut Context<'_>) -> Result<()> {
        let reduced = cx.read(self.widget_theme.state_signal())?.reduced_motion;
        let preset = if reduced {
            TransitionPreset::Instant
        } else {
            Self::selected_preset(cx.read(self.transition_preset)?.as_str())
        };
        let spec = preset.into_spec(self.transition_origin.get());
        let controls = self.clone();
        self.transition
            .start(cx, spec, move |cx| controls.apply_now(cx))
    }

    fn apply_async(&self, async_cx: &solor::AsyncContext) -> Result<()> {
        let design = async_cx.read(self.design, |v| v.clone())?;
        let variant = async_cx.read(self.variant, |v| v.clone())?;
        let contrast = async_cx.read(self.contrast, |v| v.clone())?;
        let seed = async_cx.read(self.seed, |v| *v)?;
        let is_dark = async_cx.read(self.mode, |v| v.as_str() == "dark")?;
        let theme_mode = if is_dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };

        let options = Self::build_scheme_options(variant.as_str(), contrast.as_str(), seed);
        async_cx.set(self.roles, resolve_color_roles(&options, is_dark))?;
        let next_widget_theme = Self::build_widget_theme(design.as_str(), options, theme_mode);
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
        div().w(px(312.)).child(
            Segmented::new(
                DESIGNS.map(|(id, name)| Segment::new(id, name)),
                self.design,
            )
            .full_width(true)
            .on_change(move |_, cx| controls.apply(cx)),
        )
    }

    fn options(&self, cx: &mut Context<'_>, compact: bool) -> Div {
        let caption_color = themed(cx, self.widget_theme, "foreground_secondary");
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
        let dynamic_border = themed(cx, self.widget_theme, "edge_strong");
        let dynamic_fg = themed(cx, self.widget_theme, "foreground");
        let dynamic_bg = themed(cx, self.widget_theme, "surface");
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
                        if cx.read(controls.design)?.as_str() != "neutral" {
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
        let transition = Select::new(
            self.transition_preset,
            TRANSITIONS
                .map(|(id, label, _)| SelectOption::new(id, label))
                .to_vec(),
        )
        .max_popup_height(px(360.));
        let transition_wrap = if compact {
            div().w_full().child(transition.full_width())
        } else {
            div().w(px(184.)).child(transition)
        };
        let mut group = if compact {
            div().flex_col().items_stretch().gap(px(12.))
        } else {
            div().flex_row().flex_wrap().items_center().gap(px(18.))
        };
        group = group
            .child(field("Design", caption_color, design_control))
            .child(field("Mode", caption_color, mode_wrap))
            .child(field("Transition", caption_color, transition_wrap))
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

pub(super) fn palette_color(palette: &ThemePalette, token: &str) -> Rgba {
    match token {
        "canvas" => palette.canvas,
        "surface" => palette.surface,
        "surface_raised" => palette.surface_raised,
        "surface_sunken" | "muted_surface" => palette.surface_sunken,
        "foreground" => palette.foreground,
        "foreground_secondary" => palette.foreground_secondary,
        "foreground_muted" => palette.foreground_muted,
        "foreground_disabled" => palette.foreground_disabled,
        "edge" | "border" => palette.border,
        "edge_strong" | "border_strong" => palette.border_strong,
        "divider" => palette.divider,
        "primary" => palette.primary,
        "on_primary" => palette.on_primary,
        "primary_subtle" => palette.primary_subtle,
        "primary_foreground" => palette.on_selection,
        "accent" => palette.accent,
        "on_accent" => palette.on_accent,
        "selection" => palette.selection,
        "on_selection" => palette.on_selection,
        "success" => palette.success,
        "warning" => palette.warning,
        "error" => palette.error,
        "on_error" => palette.on_error,
        "focus_ring" => palette.focus_ring,
        "surface_inverse" => palette.foreground,
        "foreground_inverse" => palette.canvas,
        _ => Rgba::new(0, 0, 0, 0),
    }
}

fn resolve(r: &ReadContext<'_>, theme: WidgetThemeRuntime, token: &str) -> Result<Rgba> {
    let palette = r.read(theme.state_signal())?.theme.palette();
    Ok(palette_color(&palette, token))
}

pub(super) fn themed_color(
    cx: &mut Context<'_>,
    theme: WidgetThemeRuntime,
    token: &'static str,
) -> Signal<Rgba> {
    themed(cx, theme, token)
}

fn themed(cx: &mut Context<'_>, theme: WidgetThemeRuntime, token: &'static str) -> Signal<Rgba> {
    cx.derived(move |r| resolve(r, theme, token))
        .expect("themed color")
}

fn role_color(
    cx: &mut Context<'_>,
    roles: Signal<M3ColorRoles>,
    pick: fn(&M3ColorRoles) -> Rgba,
) -> Signal<Rgba> {
    cx.derived(move |r| Ok(pick(r.read(roles)?)))
        .expect("material3 role color")
}

fn palette_swatches(
    cx: &mut Context<'_>,
    theme: WidgetThemeRuntime,
    pairs: &[(&'static str, &'static str)],
    compact: bool,
) -> Div {
    let tile_w = if compact { px(164.) } else { px(168.) };
    let border = themed(cx, theme, "edge");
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
                .border_color(border)
                .justify_end()
                .bg(themed(cx, theme, fill))
                .text_color(themed(cx, theme, ink))
                .child(text(fill).text_size(px(12.)).line_height(px(16.)))
        }))
}

fn role_swatches(
    cx: &mut Context<'_>,
    roles: Signal<M3ColorRoles>,
    entries: &[RoleSwatch],
    compact: bool,
) -> Div {
    let tile_w = if compact { px(164.) } else { px(168.) };
    let border = role_color(cx, roles, |r| r.outline_variant);
    div()
        .flex_row()
        .flex_wrap()
        .gap(px(8.))
        .children(entries.iter().map(|&(name, fill, ink)| {
            div()
                .w(tile_w)
                .h(px(64.))
                .p(px(10.))
                .rounded(px(10.))
                .border(px(1.))
                .border_color(border)
                .justify_end()
                .bg(role_color(cx, roles, fill))
                .text_color(role_color(cx, roles, ink))
                .child(text(name).text_size(px(12.)).line_height(px(16.)))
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
    theme: WidgetThemeRuntime,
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
    let text_view_demo = {
        const PASSAGE: &str = "The observatory opens before sunrise. Follow the marked trail to the eastern terrace.\nDrag or double-click any passage and press Ctrl/Cmd+C to copy.";
        let trail_start = PASSAGE.find("marked trail").expect("trail link");
        let trail_range = trail_start..trail_start + "marked trail".len();
        let terrace_start = PASSAGE.find("eastern terrace").expect("terrace link");
        let terrace_range = terrace_start..terrace_start + "eastern terrace".len();
        let link_ranges = vec![trail_range.clone(), terrace_range.clone()];
        let theme_sig = theme.state_signal();
        let styled_passage = cx
            .derived({
                let trail_range = trail_range.clone();
                let terrace_range = terrace_range.clone();
                move |r| {
                    let accent = r.read(theme_sig)?.theme.palette().primary;
                    let mut st = solor::text::StyledText::new(
                        SharedString::from_static(PASSAGE),
                        solor::text::TextRuns::default(),
                    )?;
                    for range in [trail_range.clone(), terrace_range.clone()] {
                        st.format(range, |f| {
                            f.font_weight(600)
                                .foreground(solor::Ink::from(accent))
                                .underline(solor::Ink::from(accent))
                        })?;
                    }
                    Ok(st)
                }
            })
            .expect("styled passage");
        let (sel_handle, sel_signal) = TextSelectionHandle::with_selection_signal(cx);
        let last_link = cx.signal(SharedString::from_static(""));
        let status_handle = sel_handle.clone();
        let status_text = cx
            .derived(move |r| {
                let clicked = r.read(last_link)?;
                if let Some(snap) = r.read(sel_signal)?.as_ref()
                    && !snap.is_empty()
                {
                    let range = snap.range();
                    let frags = status_handle
                        .range_geometry(range.clone())
                        .map_or(0, |f| f.len());
                    return Ok(SharedString::from(format!(
                        "Selected {} bytes ({} fragment{}) · {:?}",
                        range.len(),
                        frags,
                        if frags == 1 { "" } else { "s" },
                        snap.selected_text()
                    )));
                }
                if !clicked.is_empty() {
                    return Ok(SharedString::from(format!("Opened link: {clicked}")));
                }
                Ok(SharedString::from_static(
                    "Drag or double-click to select, or click an underlined link.",
                ))
            })
            .expect("text view status");
        let card = Card::new().title("Reading notes").child(
            div()
                .flex_col()
                .items_stretch()
                .gap(px(10.))
                .child(
                    TextView::new(styled_passage)
                        .w_full()
                        .text_size(px(15.))
                        .line_height(px(24.))
                        .selection_handle(&sel_handle)
                        .on_range_click(link_ranges, move |index, cx| {
                            let name = if index == 0 {
                                "marked trail"
                            } else {
                                "eastern terrace"
                            };
                            cx.set(last_link, SharedString::from_static(name))
                        }),
                )
                .child(
                    text(status_text)
                        .text_size(px(12.))
                        .line_height(px(18.))
                        .text_color(caption_color),
                ),
        );
        if compact {
            div().w_full().items_stretch().child(card)
        } else {
            div().w(px(560.)).items_stretch().child(card)
        }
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
        .child(row("Text view", caption_color, text_view_demo, compact))
        .child(row("Calendar", caption_color, schedule, compact))
        .child(row("Selection", caption_color, selection, compact))
        .child(row("Ranges", caption_color, ranges, compact))
        .child(row("Navigation", caption_color, navigation, compact))
        .child(row("Labels", caption_color, labels, compact))
        .child(row("Alerts", caption_color, alerts_wrap, compact))
}

fn data_workbench(cx: &mut Context<'_>, theme: WidgetThemeRuntime, compact: bool) -> Div {
    let surface_bg = themed(cx, theme, "surface");
    let canvas_bg = themed(cx, theme, "canvas");
    let border_fg = themed(cx, theme, "edge");
    let fg_color = themed(cx, theme, "foreground");
    let muted_fg = themed(cx, theme, "foreground_secondary");

    let tabs = cx.signal(vec![
        TabItem::new("overview", "Overview"),
        TabItem::new("tokens", "Design Tokens").accent(rgb(0x6750a4)),
        TabItem::new("metrics", "Performance").dirty(true),
        TabItem::new("settings", "Settings"),
    ]);
    let active_tab = cx.signal(Some(SharedString::from("tokens")));
    let selected_scheme = cx.signal(Some(SharedString::from("tonal")));
    let selected_contrast = cx.signal(Some(SharedString::from("medium")));
    let tags_state = TagsInputState::new(cx);
    let _ = tags_state.set_tags(cx, ["material3", "expressive", "route-c"]);
    let color_state = ColorPickerState::new(cx, rgb(0x6750a4));
    let reorder_state = ReorderState::new(cx);
    let reorder_items = cx.signal(vec![
        SharedString::from("Primary Surface"),
        SharedString::from("Navigation Chrome"),
        SharedString::from("Data Table Layer"),
    ]);
    let last_command = cx.signal(SharedString::from("Select a command below"));

    let panel = |title: &'static str, body: Div| {
        div()
            .flex_col()
            .items_stretch()
            .min_w(px(0.))
            .gap(px(10.))
            .p(px(14.))
            .rounded(px(12.))
            .bg(canvas_bg)
            .border(px(1.))
            .border_color(border_fg)
            .child(label(title, 12., 16.).text_color(muted_fg))
            .child(body)
    };

    let number_panel = panel(
        "NumberInput (Outlined & Filled)",
        div()
            .flex_col()
            .items_stretch()
            .gap(px(8.))
            .child(
                NumberInput::new()
                    .default_value(48.0)
                    .prefix("Gap")
                    .suffix("dp")
                    .full_width(true),
            )
            .child(
                NumberInput::new()
                    .variant("filled")
                    .default_value(1.25)
                    .step(0.25)
                    .precision(2)
                    .prefix("Scale")
                    .suffix("x")
                    .full_width(true),
            ),
    );

    let combobox_panel = panel(
        "Combobox (Searchable Select)",
        div()
            .flex_col()
            .items_stretch()
            .gap(px(8.))
            .child(
                Combobox::new(
                    selected_scheme,
                    vec![
                        ComboboxOption::new("tonal", "Tonal Spot"),
                        ComboboxOption::new("vibrant", "Vibrant"),
                        ComboboxOption::new("expressive", "Expressive"),
                    ],
                )
                .variant("outlined")
                .full_width(true),
            )
            .child(
                Combobox::new(
                    selected_contrast,
                    vec![
                        ComboboxOption::new("std", "Standard"),
                        ComboboxOption::new("medium", "Medium"),
                        ComboboxOption::new("high", "High"),
                    ],
                )
                .variant("filled")
                .full_width(true),
            ),
    );

    let tags_panel = panel(
        "TagsInput (Chips & Pill Tags)",
        div()
            .flex_col()
            .items_stretch()
            .gap(px(8.))
            .child(
                TagsInput::new(tags_state.clone())
                    .placeholder("Add tag...")
                    .full_width(true),
            )
            .child(
                TagsInput::new(tags_state)
                    .variant("filled")
                    .pill_tags(true)
                    .full_width(true),
            ),
    );

    let palette_widget = div()
        .flex_col()
        .items_stretch()
        .min_w(px(0.))
        .gap(px(6.))
        .child(
            CommandPalette::inline(vec![
                CommandItem::new("theme", "Switch Design System")
                    .description("Toggle between Neutral and Material 3")
                    .group("Appearance")
                    .icon(BuiltinIcon::Search)
                    .shortcut(Key::K.with(Modifier::Secondary)),
                CommandItem::new("contrast", "Increase Contrast")
                    .description("Apply HCT Medium or High contrast")
                    .group("Appearance")
                    .shortcut(Key::C.with(Modifier::Secondary)),
                CommandItem::new("export", "Export Theme Tokens")
                    .description("Write resolved roles snapshot")
                    .group("Workspace")
                    .shortcut(Key::E.with(Modifier::Secondary)),
            ])
            .variant("compact")
            .on_invoke(move |item, cx| {
                let label = item.label.read_in(cx)?;
                cx.set(
                    last_command,
                    SharedString::from(format!("Ran command: {label}")),
                )
            })
            .w_full(),
        )
        .child(
            text(solor::style::Property::from_signal(
                last_command,
                Clone::clone,
            ))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(muted_fg),
        );

    let color_panel = panel(
        "ColorPicker + AlphaSlider + Trigger",
        div()
            .flex_col()
            .items_stretch()
            .gap(px(8.))
            .child(
                div()
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        ColorPickerTrigger::from_state(color_state)
                            .size(ControlSize::Sm)
                            .active(true),
                    )
                    .child(ColorPickerTrigger::from_state(color_state).size(ControlSize::Md)),
            )
            .child(ColorPicker::new(color_state).size(ControlSize::Sm).w_full())
            .child(AlphaSlider::new(color_state)),
    );

    let reorder_panel = panel(
        "ReorderableList (Drag Handles)",
        div().w_full().min_w(px(0.)).child(
            ReorderableList::new(reorder_state, reorder_items, move |id, ctx| {
                div()
                    .w_full()
                    .h(px(42.))
                    .px(px(10.))
                    .flex_row()
                    .items_center()
                    .gap(px(8.))
                    .child(ctx.default_handle())
                    .child(text(id.clone()).text_size(px(13.)).text_color(fg_color))
            })
            .on_reorder(move |ev, cx| {
                cx.update_in_place(reorder_items, |items| {
                    apply_reorder(items, ev.from, ev.to);
                })
            })
            .w_full()
            .h(px(176.)),
        ),
    );

    let table_widget = Table::new(
        if compact {
            vec![
                TableColumn::new("service", "Service")
                    .flex(1.4)
                    .sortable(true),
                TableColumn::new("latency", "P95")
                    .width(px(72.))
                    .align(TableAlign::Right)
                    .sortable(true),
                TableColumn::new("status", "Status").flex(1.0),
            ]
        } else {
            vec![
                TableColumn::new("service", "Service")
                    .width(px(190.))
                    .sortable(true),
                TableColumn::new("region", "Region")
                    .width(px(120.))
                    .sortable(true),
                TableColumn::new("latency", "P95")
                    .width(px(86.))
                    .align(TableAlign::Right)
                    .sortable(true),
                TableColumn::new("status", "Status")
                    .flex(1.0)
                    .sortable(true),
            ]
        },
        if compact {
            vec![
                TableRow::new("r1", ["solor-render-cpu", "4.2 ms", "Healthy"]),
                TableRow::new("r2", ["solor-widgets", "2.8 ms", "Healthy"]),
                TableRow::new("r3", ["solor-material3", "6.1 ms", "Active"]),
                TableRow::new("r4", ["solor-gallery", "3.4 ms", "Healthy"]),
            ]
        } else {
            vec![
                TableRow::new("r1", ["solor-render-cpu", "us-west-2", "4.2 ms", "Healthy"]),
                TableRow::new("r2", ["solor-widgets", "eu-central-1", "2.8 ms", "Healthy"]),
                TableRow::new("r3", ["solor-material3", "ap-east-1", "6.1 ms", "Active"]),
                TableRow::new("r4", ["solor-gallery", "us-east-1", "3.4 ms", "Healthy"]),
            ]
        },
    )
    .striped(true)
    .checkable(true)
    .default_selected(["r2"])
    .default_checked(["r1", "r2"])
    .default_sort(Some(TableSort::asc("service")))
    .w_full()
    .h(px(236.));

    let tree_widget = TreeView::new(vec![
        TreeNode::new("crates", "crates").badge("5").children([
            TreeNode::new("widgets", "solor-widgets")
                .badge("M3e")
                .children([
                    TreeNode::new("table", "table/mod.rs"),
                    TreeNode::new("tree", "tree_view/mod.rs"),
                    TreeNode::new("tabs", "tab_strip.rs"),
                ]),
            TreeNode::new("neutral", "solor-neutral"),
            TreeNode::new("m3", "solor-material3"),
        ]),
        TreeNode::new("cargo", "Cargo.toml").badge("ws"),
    ])
    .default_expand_all(true)
    .checkable(TreeCheckMode::Cascade)
    .default_checked(["table", "tree"])
    .selected("widgets")
    .w_full()
    .h(px(236.));

    let tab_strip_bar = div()
        .w_full()
        .min_w(px(0.))
        .rounded(px(10.))
        .overflow_hidden()
        .border(px(1.))
        .border_color(border_fg)
        .child(TabStrip::new(tabs).active(active_tab).w_full());

    let (row_inputs, row_pickers, row_data) = if compact {
        (
            div()
                .flex_col()
                .items_stretch()
                .gap(px(12.))
                .child(number_panel)
                .child(combobox_panel)
                .child(tags_panel),
            div()
                .flex_col()
                .items_stretch()
                .gap(px(12.))
                .child(palette_widget)
                .child(color_panel)
                .child(reorder_panel),
            div()
                .flex_col()
                .items_stretch()
                .gap(px(12.))
                .child(table_widget)
                .child(tree_widget),
        )
    } else {
        (
            div()
                .flex_row()
                .flex_wrap()
                .items_stretch()
                .gap(px(12.))
                .child(number_panel.w(px(250.)))
                .child(combobox_panel.w(px(260.)))
                .child(tags_panel.flex_1().min_w(px(260.))),
            div()
                .flex_row()
                .flex_wrap()
                .items_stretch()
                .gap(px(12.))
                .child(palette_widget.flex_1().min_w(px(320.)))
                .child(color_panel.w(px(280.)))
                .child(reorder_panel.flex_1().min_w(px(240.))),
            div()
                .flex_row()
                .flex_wrap()
                .items_stretch()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(380.))
                        .items_stretch()
                        .child(table_widget),
                )
                .child(div().w(px(300.)).items_stretch().child(tree_widget)),
        )
    };

    let row_charts = charts_showcase(cx, compact, muted_fg, border_fg);

    div()
        .items_stretch()
        .gap(px(14.))
        .p(px(if compact { 14. } else { 20. }))
        .rounded(px(16.))
        .bg(surface_bg)
        .text_color(fg_color)
        .child(tab_strip_bar)
        .child(row_inputs)
        .child(row_pickers)
        .child(row_data)
        .child(row_charts)
}

fn charts_showcase(
    cx: &mut Context<'_>,
    compact: bool,
    muted_fg: Signal<Rgba>,
    border_color: Signal<Rgba>,
) -> Div {
    let latency_p95: Vec<ChartPoint> = (0..18)
        .map(|i| {
            let x = i as f64;
            let y = 32.0 + (x * 0.65).sin() * 14.0 + (x * 0.25).cos() * 6.0;
            ChartPoint::new(x, y)
        })
        .collect();
    let latency_avg: Vec<ChartPoint> = (0..18)
        .map(|i| {
            let x = i as f64;
            let y = 18.0 + (x * 0.45).sin() * 6.0;
            ChartPoint::new(x, y)
        })
        .collect();

    let line_chart = LineChart::new([
        ChartSeries::new("P95 (ms)", latency_p95).show_dots(true),
        ChartSeries::new("Mean (ms)", latency_avg).dashed(px(5.0), px(4.0)),
    ])
    .curve(CurveMode::Smooth)
    .grid(
        ChartGridConfig::new()
            .horizontal(true)
            .vertical(true)
            .dashed(true),
    )
    .reference_line(ChartReferenceLine::y(42.0).label("SLA"))
    .height(px(210.));

    let rev_a: Vec<ChartPoint> = (0..12)
        .map(|i| {
            ChartPoint::new(
                i as f64,
                420.0 + (i as f64 * 0.5).sin() * 90.0 + i as f64 * 18.0,
            )
        })
        .collect();
    let rev_b: Vec<ChartPoint> = (0..12)
        .map(|i| {
            ChartPoint::new(
                i as f64,
                240.0 + (i as f64 * 0.7).cos() * 60.0 + i as f64 * 12.0,
            )
        })
        .collect();

    let area_chart = AreaChart::new([
        ChartSeries::new("Core UI", rev_a),
        ChartSeries::new("Effects", rev_b),
    ])
    .stack_mode(AreaStackMode::Stacked)
    .curve(CurveMode::Smooth)
    .height(px(210.));

    let bar_cats = vec!["Q1", "Q2", "Q3", "Q4", "Q5", "Q6"];
    let bar_chart = BarChart::new(
        bar_cats,
        [
            BarSeries::new("Throughput", vec![64.0, 82.0, 75.0, 96.0, 88.0, 104.0]),
            BarSeries::new("Delta", vec![12.0, 18.0, -9.0, 21.0, -6.0, 16.0]),
        ],
    )
    .orientation(BarOrientation::Vertical)
    .layout(BarLayout::Grouped)
    .reference_line(ChartReferenceLine::y(0.0))
    .height(px(210.));

    let initial_stream: Vec<ChartPoint> = (0..20_000)
        .map(|i| {
            let x = i as f64;
            let y = 50.0 + (x * 0.013).sin() * 24.0 + (x * 0.09).cos() * 8.0;
            ChartPoint::new(x, y)
        })
        .collect();
    let stream = ChartStream::with_points(cx, 25_000, initial_stream);
    let stream_vp = ChartViewportState::new(cx);
    let next_x = cx.signal(20_000_usize);
    let count_label = cx
        .derived(move |r| {
            let len = stream.len(r)?;
            Ok(SharedString::from(format!(
                "{len} samples (LTTB 512 pts) — wheel to zoom, drag to pan, double-click to reset"
            )))
        })
        .expect("stream count label");

    let stream_chart = LineChart::new([ChartSeries::new("Telemetry", stream)])
        .viewport(stream_vp.clone())
        .zoomable(true)
        .pannable(true)
        .legend(ChartLegendPosition::None)
        .x_axis(ChartAxisConfig::new().tick_count(6))
        .y_axis(ChartAxisConfig::new().include_zero(false))
        .height(px(210.));

    let donut_selected = cx.signal(SharedString::from_static("Click a slice to inspect"));
    let donut_chart = DonutChart::new([
        PieSlice::new("Rendering", 980.0),
        PieSlice::new("Layout", 540.0),
        PieSlice::new("Text Cache", 490.0),
        PieSlice::new("Textures", 390.0),
    ])
    .corner_radius(px(4.))
    .hover_offset(px(7.))
    .center_content(
        div()
            .flex_col()
            .items_center()
            .gap(px(2.))
            .child(label("2.4 GB", 15.0, 20.0))
            .child(
                text(donut_selected)
                    .text_size(px(10.5))
                    .line_height(px(14.))
                    .text_color(muted_fg),
            ),
    )
    .on_select(move |hit, cx| {
        cx.set(
            donut_selected,
            SharedString::from(format!("{} ({:.0}%)", hit.label, hit.percentage)),
        )
    })
    .height(px(210.));

    let scatter_a: Vec<ScatterPoint> = vec![
        ScatterPoint::new(12.0, 44.0)
            .with_size(120.0)
            .with_label("us-east"),
        ScatterPoint::new(18.0, 58.0)
            .with_size(240.0)
            .with_label("eu-west"),
        ScatterPoint::new(26.0, 67.0)
            .with_size(310.0)
            .with_label("ap-south"),
        ScatterPoint::new(34.0, 51.0)
            .with_size(170.0)
            .with_label("us-west"),
        ScatterPoint::new(43.0, 79.0)
            .with_size(420.0)
            .with_label("eu-central"),
        ScatterPoint::new(52.0, 84.0)
            .with_size(360.0)
            .with_label("ap-east"),
    ];
    let scatter_b: Vec<ScatterPoint> = vec![
        ScatterPoint::new(15.0, 31.0).with_size(90.0),
        ScatterPoint::new(23.0, 47.0).with_size(190.0),
        ScatterPoint::new(31.0, 39.0).with_size(140.0),
        ScatterPoint::new(40.0, 63.0).with_size(275.0),
        ScatterPoint::new(48.0, 56.0).with_size(210.0),
    ];
    let scatter_chart = ScatterChart::new([
        ScatterSeries::new("Edge Nodes", scatter_a).shape(ScatterMarkerShape::Circle),
        ScatterSeries::new("Core Relays", scatter_b).shape(ScatterMarkerShape::Diamond),
    ])
    .bubble_radius_range(px(5.0), px(15.0))
    .zoomable(true)
    .pannable(true)
    .height(px(210.));

    let spark_hover_sig = cx.signal(SharedString::from_static("Hover area sparkline"));
    let spark_row = div()
        .flex_row()
        .flex_wrap()
        .items_stretch()
        .gap(px(12.))
        .child(
            div()
                .flex_1()
                .min_w(px(170.))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(10.))
                .border(px(1.))
                .border_color(border_color)
                .child(
                    div()
                        .flex_col()
                        .gap(px(2.))
                        .child(label("Frame Rate", 11.5, 16.0).text_color(muted_fg))
                        .child(label("119.4 fps", 15.0, 20.0)),
                )
                .child(
                    Sparkline::new(vec![108.0, 112.0, 110.0, 116.0, 118.0, 117.0, 120.0, 119.4])
                        .kind(SparklineKind::Line)
                        .curve(CurveMode::Smooth)
                        .show_end_dot(true)
                        .width(px(96.))
                        .height(px(34.)),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(170.))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(10.))
                .border(px(1.))
                .border_color(border_color)
                .child(
                    div()
                        .flex_col()
                        .gap(px(2.))
                        .child(label("GPU Memory", 11.5, 16.0).text_color(muted_fg))
                        .child(
                            text(spark_hover_sig)
                                .text_size(px(12.0))
                                .line_height(px(18.)),
                        ),
                )
                .child(
                    Sparkline::new(vec![28.0, 34.0, 31.0, 42.0, 39.0, 48.0, 45.0, 51.0])
                        .kind(SparklineKind::Area)
                        .curve(CurveMode::Smooth)
                        .reference_value(40.0)
                        .interactive(true)
                        .on_hover(move |hit, cx| {
                            let label = match hit {
                                Some(h) => SharedString::from(format!("{:.1} MB", h.value)),
                                None => SharedString::from_static("Hover area sparkline"),
                            };
                            cx.set(spark_hover_sig, label)
                        })
                        .width(px(96.))
                        .height(px(34.)),
                ),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(170.))
                .flex_row()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .p(px(10.))
                .rounded(px(10.))
                .border(px(1.))
                .border_color(border_color)
                .child(
                    div()
                        .flex_col()
                        .gap(px(2.))
                        .child(label("Net Delta", 11.5, 16.0).text_color(muted_fg))
                        .child(label("+14.2%", 15.0, 20.0)),
                )
                .child(
                    Sparkline::new(vec![4.0, -2.0, 6.0, 9.0, -4.0, 7.0, 11.0, 14.2])
                        .kind(SparklineKind::Bar)
                        .width(px(96.))
                        .height(px(34.)),
                ),
        );

    let panel = |title: &'static str, body: Div| {
        div()
            .flex_col()
            .items_stretch()
            .gap(px(8.))
            .p(px(12.))
            .rounded(px(12.))
            .border(px(1.))
            .border_color(border_color)
            .child(label(title, 12.0, 16.0).text_color(muted_fg))
            .child(body)
    };

    let line_panel = panel(
        "LineChart (Smooth + Dashed Reference)",
        div().child(line_chart),
    );
    let area_panel = panel("AreaChart (Stacked + Gradient)", div().child(area_chart));
    let bar_panel = panel(
        "BarChart (Grouped + Positive/Negative)",
        div().child(bar_chart),
    );
    let donut_panel = panel(
        "DonutChart (Center KPI + Interactive Legend)",
        div().child(donut_chart),
    );
    let scatter_panel = panel(
        "ScatterChart (Shapes + Bubble Size + Zoom/Pan)",
        div().child(scatter_chart),
    );
    let spark_panel = panel("Sparkline (Line / Area / Bar KPI Strip)", spark_row);
    let stream_panel = panel(
        "Streaming LineChart (20,000+ pts + LTTB + Zoom/Pan)",
        div()
            .flex_col()
            .items_stretch()
            .gap(px(8.))
            .child(
                div()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap(px(8.))
                    .child(
                        Button::new("Stream +250 pts")
                            .variant("secondary")
                            .size(ControlSize::Sm)
                            .on_press(move |cx| {
                                let start = *cx.read(next_x)?;
                                let batch: Vec<ChartPoint> = (0..250)
                                    .map(|offset| {
                                        let x = (start + offset) as f64;
                                        let y = 50.0
                                            + (x * 0.013).sin() * 24.0
                                            + (x * 0.09).cos() * 8.0;
                                        ChartPoint::new(x, y)
                                    })
                                    .collect();
                                stream.extend(cx, batch)?;
                                cx.set(next_x, start + 250)
                            }),
                    )
                    .child(
                        Button::new("Reset Zoom")
                            .variant("text")
                            .size(ControlSize::Sm)
                            .on_press(move |cx| {
                                stream_vp.reset(cx)?;
                                Ok(())
                            }),
                    )
                    .child(
                        text(count_label)
                            .text_size(px(11.5))
                            .line_height(px(16.))
                            .text_color(muted_fg),
                    ),
            )
            .child(stream_chart),
    );

    if compact {
        div()
            .flex_col()
            .items_stretch()
            .gap(px(12.))
            .child(line_panel)
            .child(area_panel)
            .child(bar_panel)
            .child(donut_panel)
            .child(scatter_panel)
            .child(spark_panel)
            .child(stream_panel)
    } else {
        div()
            .flex_col()
            .items_stretch()
            .gap(px(12.))
            .child(
                div()
                    .flex_row()
                    .items_stretch()
                    .gap(px(12.))
                    .child(line_panel.flex_1().min_w(px(280.)))
                    .child(area_panel.flex_1().min_w(px(280.))),
            )
            .child(
                div()
                    .flex_row()
                    .items_stretch()
                    .gap(px(12.))
                    .child(bar_panel.flex_1().min_w(px(280.)))
                    .child(donut_panel.flex_1().min_w(px(280.))),
            )
            .child(
                div()
                    .flex_row()
                    .items_stretch()
                    .gap(px(12.))
                    .child(scatter_panel.flex_1().min_w(px(280.)))
                    .child(stream_panel.flex_1().min_w(px(280.))),
            )
            .child(spark_panel)
    }
}

const SEMANTIC: [(&str, &str); 12] = [
    ("canvas", "foreground"),
    ("surface", "foreground"),
    ("surface_raised", "foreground"),
    ("surface_sunken", "foreground_secondary"),
    ("primary", "on_primary"),
    ("primary_subtle", "primary_foreground"),
    ("accent", "on_accent"),
    ("selection", "on_selection"),
    ("success", "on_primary"),
    ("warning", "on_primary"),
    ("error", "on_error"),
    ("edge", "foreground"),
];

type RoleSwatch = (
    &'static str,
    fn(&M3ColorRoles) -> Rgba,
    fn(&M3ColorRoles) -> Rgba,
);

const ROLES: [RoleSwatch; 18] = [
    ("m3_primary", |r| r.primary, |r| r.on_primary),
    (
        "m3_primary_container",
        |r| r.primary_container,
        |r| r.on_primary_container,
    ),
    ("m3_secondary", |r| r.secondary, |r| r.on_secondary),
    (
        "m3_secondary_container",
        |r| r.secondary_container,
        |r| r.on_secondary_container,
    ),
    ("m3_tertiary", |r| r.tertiary, |r| r.on_tertiary),
    (
        "m3_tertiary_container",
        |r| r.tertiary_container,
        |r| r.on_tertiary_container,
    ),
    ("m3_error", |r| r.error, |r| r.on_error),
    (
        "m3_error_container",
        |r| r.error_container,
        |r| r.on_error_container,
    ),
    ("m3_surface_dim", |r| r.surface_dim, |r| r.on_surface),
    ("m3_surface", |r| r.surface, |r| r.on_surface),
    ("m3_surface_bright", |r| r.surface_bright, |r| r.on_surface),
    (
        "m3_surface_container_lowest",
        |r| r.surface_container_lowest,
        |r| r.on_surface,
    ),
    (
        "m3_surface_container_low",
        |r| r.surface_container_low,
        |r| r.on_surface,
    ),
    (
        "m3_surface_container",
        |r| r.surface_container,
        |r| r.on_surface,
    ),
    (
        "m3_surface_container_high",
        |r| r.surface_container_high,
        |r| r.on_surface,
    ),
    (
        "m3_surface_container_highest",
        |r| r.surface_container_highest,
        |r| r.on_surface,
    ),
    (
        "m3_inverse_surface",
        |r| r.inverse_surface,
        |r| r.inverse_on_surface,
    ),
    ("m3_outline", |r| r.outline, |r| r.surface),
];

fn elevation_surface(roles: &M3ColorRoles, level: Elevation) -> Rgba {
    match level {
        Elevation::Level0 => roles.surface,
        Elevation::Level1 => roles.surface_container_low,
        Elevation::Level2 => roles.surface_container,
        Elevation::Level3 => roles.surface_container_high,
        Elevation::Level4 | Elevation::Level5 => roles.surface_container_highest,
    }
}

fn m3_foundations(cx: &mut Context<'_>, roles: Signal<M3ColorRoles>, compact: bool) -> Div {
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
                .bg(role_color(cx, roles, |r| r.secondary_container))
                .text_color(role_color(cx, roles, |r| r.on_secondary_container))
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
                .bg(role_color(cx, roles, |r| r.primary))
                .text_color(role_color(cx, roles, |r| r.on_primary))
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
                .derived(move |r| -> Result<Rc<[BoxShadow]>> {
                    let shadow_tint = r.read(roles)?.shadow;
                    Ok(level.box_shadows(shadow_tint))
                })
                .expect("elevation shadows");
            let fill = cx
                .derived(move |r| Ok(elevation_surface(r.read(roles)?, level)))
                .expect("elevation surface");
            div()
                .w(px(116.))
                .h(px(64.))
                .p(px(10.))
                .rounded(ShapeScale::Medium.radius())
                .bg(fill)
                .text_color(role_color(cx, roles, |r| r.on_surface))
                .shadow(shadows)
                .justify_end()
                .child(
                    text(format!("Level {idx} ({}dp)", level.dp().get() as u32))
                        .text_size(px(12.))
                        .line_height(px(16.)),
                )
        }),
    );

    let caption_color = role_color(cx, roles, |r| r.on_surface_variant);
    let motion_fill = role_color(cx, roles, |r| r.tertiary_container);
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
            .text_color(role_color(cx, roles, |r| r.on_surface));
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
            .text_color(role_color(cx, roles, |r| r.on_surface))
    };

    div()
        .items_stretch()
        .gap(px(16.))
        .p(px(20.))
        .rounded(ShapeScale::Large.radius())
        .bg(role_color(cx, roles, |r| r.surface))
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

/// Design page: selection controls, a widget sampler, and the resolved color palette.
pub(super) fn page(controls: DesignControls, compact: bool) -> impl IntoElement {
    solor::component(move |cx| {
        let theme = controls.widget_theme;
        let roles = controls.roles;
        let semantic = palette_swatches(cx, theme, &SEMANTIC, compact);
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
            .child(label("Composite & data widgets", 17., 26.))
            .child(data_workbench(cx, theme, compact))
            .child_when(controls.material, move || {
                solor::component(move |cx| {
                    div()
                        .items_stretch()
                        .gap(px(14.))
                        .child(label("Material 3 foundations", 17., 26.))
                        .child(m3_foundations(cx, roles, compact))
                        .child(label("Material 3 color roles", 17., 26.))
                        .child(role_swatches(cx, roles, &ROLES, compact))
                })
            })
            .child(label("Theme palette", 17., 26.))
            .child(semantic)
    })
}
