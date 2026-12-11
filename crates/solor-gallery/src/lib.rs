//! Interactive specimens of Solor typography, fills and layout.
#[cfg(feature = "media")]
mod audio;
mod design;
mod files;
mod lists;
mod markets;
mod notes;
mod specimens;
mod tone_sheet;
mod transitions;

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Div, Fill, Gradient, IntoElement, Render, ResizeEdge, Rgba, Signal,
    Styled, Ui, checkerboard,
    clipboard::Clipboard,
    color_stop, component, diagonal_stripes, div,
    keyboard::{Key, KeyBinding},
    layout::{Origin, Size},
    linear_gradient,
    platform::{TitleBarControls, WindowHandle, WindowInsets},
    px, rgb, rgba,
    style::Property,
    text,
};
use solor_neutral::NeutralTheme;
use solor_widgets::{
    Divider, ScrollArea, ScrollbarMode, ScrollbarVisibility, Select, SelectOption, ThemeRuntime,
    WidgetThemeRuntime, provide_theme, provide_widget_theme,
};
use std::{cell::RefCell, rc::Rc, task::Waker};

const PAPER: Rgba = rgb(0xf9f8fc);
const INK: Rgba = rgb(0x232339);
const MUTED: Rgba = rgb(0x64637a);
const LINE: Rgba = rgb(0xdedee8);
const LILAC: Rgba = rgb(0xdad3ff);
const PAGES: [(&str, &str); 8] = [
    ("files", "Files"),
    ("lists", "Lists"),
    ("markets", "Markets"),
    ("notes", "Notebook"),
    ("typography", "Typography"),
    ("paint", "Paint"),
    ("layout", "Layout"),
    ("design", "Design systems"),
];

fn label(value: &'static str, size: f32, leading: f32) -> impl IntoElement + Styled {
    text(value)
        .text_size(px(size))
        .line_height(px(leading))
        .whitespace_nowrap()
}

fn theme_color(cx: &mut Context<'_>, token: &'static str, fallback: Rgba) -> Signal<Rgba> {
    if let Some(&theme) = cx.use_context::<ThemeRuntime>() {
        design::themed_color(cx, theme, token)
    } else {
        cx.signal(fallback)
    }
}

fn mode_color(cx: &mut Context<'_>, light: Rgba, dark_token: &'static str) -> Signal<Rgba> {
    if let Some(&theme) = cx.use_context::<ThemeRuntime>() {
        let state = theme.state_signal();
        cx.derived(move |r| {
            let state = r.read(state)?;
            if state.store.mode() == "dark" {
                let context = solor_widgets::ResolveContext::new(
                    state.store.theme(),
                    state.store.mode(),
                    &state.style_set,
                )?;
                Ok(context
                    .resolve(&solor_widgets::StyleValue::from(
                        solor_widgets::Token::<Rgba>::new(dark_token),
                    ))
                    .unwrap_or(light))
            } else {
                Ok(light)
            }
        })
        .expect("mode color")
    } else {
        cx.signal(light)
    }
}

fn viewport_focus_indicator(paint: &mut solor::PaintContext<'_>) -> anyhow::Result<()> {
    paint.fill_rect(
        Origin::default(),
        Size {
            width: paint.size.width,
            height: px(2.0),
        },
        MUTED,
    )
}

fn rule() -> impl IntoElement {
    Divider::horizontal()
}

#[derive(Clone, Copy)]
struct Choice {
    selected: Signal<bool>,
    background: Signal<Rgba>,
    ink: Signal<Rgba>,
}

#[derive(Clone, Copy)]
struct Selection<const N: usize> {
    choices: [Choice; N],
}

impl<const N: usize> Selection<N> {
    fn new(cx: &mut Context<'_>, initial: usize, accent: bool) -> Self {
        let theme = cx.use_context::<ThemeRuntime>().copied();
        let fallback = if accent {
            [(rgb(0xf0eff7), MUTED), (rgb(0xded9fe), rgb(0x332a6a))]
        } else {
            [(rgb(0xefedf5), INK), (INK, PAPER)]
        };
        let choices = std::array::from_fn(|i| {
            let selected = cx.signal(i == initial);
            let (background, ink) = if let Some(theme) = theme {
                let state = theme.state_signal();
                let colors = cx
                    .derived(move |r| {
                        let is_selected = *r.read(selected)?;
                        let state = r.read(state)?;
                        let context = solor_widgets::ResolveContext::new(
                            state.store.theme(),
                            state.store.mode(),
                            &state.style_set,
                        )?;
                        let resolve =
                            |name: &'static str, fb: Rgba| {
                                context
                                    .resolve(&solor_widgets::StyleValue::from(
                                        solor_widgets::Token::<Rgba>::new(name),
                                    ))
                                    .unwrap_or(fb)
                            };
                        let pair = if accent {
                            if is_selected {
                                (
                                    resolve("primary_subtle", fallback[1].0),
                                    resolve("primary_foreground", fallback[1].1),
                                )
                            } else {
                                (
                                    Rgba::new(0, 0, 0, 0),
                                    resolve("foreground_secondary", fallback[0].1),
                                )
                            }
                        } else if is_selected {
                            (
                                resolve("surface_inverse", fallback[1].0),
                                resolve("foreground_inverse", fallback[1].1),
                            )
                        } else {
                            (
                                resolve("muted_surface", fallback[0].0),
                                resolve("foreground", fallback[0].1),
                            )
                        };
                        Ok(pair)
                    })
                    .expect("selection colors");
                let background = cx
                    .derived(move |r| Ok(r.read(colors)?.0))
                    .expect("selection bg");
                let ink = cx
                    .derived(move |r| Ok(r.read(colors)?.1))
                    .expect("selection ink");
                (background, ink)
            } else {
                let background = cx
                    .derived(move |r| Ok(fallback[usize::from(*r.read(selected)?)].0))
                    .expect("selection bg");
                let ink = cx
                    .derived(move |r| Ok(fallback[usize::from(*r.read(selected)?)].1))
                    .expect("selection ink");
                (background, ink)
            };
            Choice {
                selected,
                background,
                ink,
            }
        });
        Self { choices }
    }

    fn new_fixed(cx: &mut Context<'_>, initial: usize, accent: bool) -> Self {
        let colors = if accent {
            [(rgb(0xf0eff7), MUTED), (rgb(0xded9fe), rgb(0x332a6a))]
        } else {
            [(rgb(0xefedf5), INK), (INK, PAPER)]
        };
        let choices = std::array::from_fn(|i| {
            let selected = cx.signal(i == initial);
            let background = cx
                .derived(move |r| Ok(colors[usize::from(*r.read(selected)?)].0))
                .expect("fixed selection bg");
            let ink = cx
                .derived(move |r| Ok(colors[usize::from(*r.read(selected)?)].1))
                .expect("fixed selection ink");
            Choice {
                selected,
                background,
                ink,
            }
        });
        Self { choices }
    }

    fn flags(self) -> [Signal<bool>; N] {
        self.choices.map(|choice| choice.selected)
    }

    fn select(self, index: usize, cx: &mut Context<'_>) -> Result<()> {
        for (i, choice) in self.choices.into_iter().enumerate() {
            cx.set(choice.selected, i == index)?;
        }
        Ok(())
    }

    fn buttons(self, names: [&'static str; N]) -> Div {
        self.buttons_with(names, |_, _| Ok(()))
    }

    fn buttons_with(
        self,
        names: [&'static str; N],
        changed: impl Fn(usize, &mut Context<'_>) -> Result<()> + Clone + 'static,
    ) -> Div {
        self.buttons_on_select(names, move |index, cx| {
            self.select(index, cx)?;
            changed(index, cx)
        })
    }

    fn buttons_on_select(
        self,
        names: [&'static str; N],
        select: impl Fn(usize, &mut Context<'_>) -> Result<()> + Clone + 'static,
    ) -> Div {
        div()
            .flex_row()
            .flex_wrap()
            .gap(px(3.0))
            .children(names.into_iter().enumerate().map(|(i, name)| {
                let choice = self.choices[i];
                let button = div()
                    .px(px(10.0))
                    .h(px(30.0))
                    .justify_center()
                    .rounded(px(8.0))
                    .bg(choice.background)
                    .text_color(choice.ink)
                    .child(label(name, 13.0, 18.0));
                let select = select.clone();
                activation_button(button, None, move |cx| {
                    if !*cx.read(choice.selected)? {
                        select(i, cx)?;
                    }
                    Ok(())
                })
            }))
    }
}

struct ActivateChoice;

fn activation_button(
    button: Div,
    accent: Option<Rgba>,
    activate: impl Fn(&mut Context<'_>) -> Result<()> + Clone + 'static,
) -> Div {
    button
        .cursor_pointer()
        .focus_indicator(move |paint| {
            let inset = px(10.).min(paint.size.width / 2.);
            paint.fill_rounded_rect(
                Origin {
                    x: inset,
                    y: (paint.size.height - px(4.)).max(px(0.)),
                },
                Size {
                    width: paint.size.width - inset * 2.,
                    height: paint.size.height.min(px(2.)),
                },
                px(1.),
                match accent {
                    Some(color) => color.into(),
                    None => paint.text_color()?,
                },
            )
        })
        .on_click(activate.clone())
        .on_action(move |_: &ActivateChoice, cx| activate(cx))
}

fn brand() -> impl IntoElement {
    let mark = div()
        .size(px(26.0))
        .rounded(px(8.0))
        .bg(LILAC)
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .children(
            [8.0, 14.0, 8.0].map(|width| div().w(px(width)).h(px(2.5)).rounded(px(2.0)).bg(INK)),
        );
    solor_widgets::Tooltip::new(
        "Open the Solor repository",
        activation_button(
            div()
                .flex_row()
                .gap(px(9.0))
                .items_center()
                .child(mark)
                .child(label("Solor Gallery", 17.0, 24.0)),
            Some(LILAC),
            |cx| {
                cx.spawn(|_| async {
                    solor_platform::open_url("https://github.com/cradiy/solor").await
                });
                Ok(())
            },
        ),
    )
}

struct TitlebarInsetState {
    client_decorations: bool,
    fullscreen: bool,
    dirty: bool,
    waker: Option<Waker>,
}

/// Prepared gallery state ready to mount into a UI window.
pub struct Gallery {
    #[cfg(feature = "media")]
    player: solor_media::AudioPlayer,
    clipboard: Clipboard,
    ramp: Gradient,
    patterns: [Fill; 2],
}

impl Gallery {
    /// Configures the supplied UI and prepares gallery assets before opening a window.
    pub fn prepare(mut ui: Ui) -> Result<(Ui, Self)> {
        let clipboard = ui.clipboard();
        ui.bind_keys([
            KeyBinding::new(Key::Enter, ActivateChoice),
            KeyBinding::new(Key::Space, ActivateChoice),
        ]);
        lists::bind_keys(&mut ui);
        markets::bind_keys(&mut ui);
        tone_sheet::bind_keys(&mut ui);
        let ramp = linear_gradient(
            110.0,
            specimens::STOPS.map(|(at, color, _)| color_stop(color, at)),
        )?;
        let overlay_ink = rgba(0x201e394d);
        let patterns = [
            checkerboard(overlay_ink, px(10.0))?.into(),
            diagonal_stripes(overlay_ink, px(2.5), px(5.0))?.into(),
        ];
        Ok((
            ui,
            Self {
                #[cfg(feature = "media")]
                player: solor_media::AudioPlayer::with_backend(
                    solor_media_backend::SystemAudioBackend,
                )?,
                clipboard,
                ramp,
                patterns,
            },
        ))
    }

    /// Creates the root component with a header adapted to the supplied window.
    pub fn into_root(self, window: Option<WindowHandle>) -> impl Render {
        build_root(self, window)
    }
}

/// Configures the supplied UI and creates the gallery's unmounted root component.
pub fn gallery(ui: Ui) -> Result<(Ui, impl Render)> {
    let (ui, prepared) = Gallery::prepare(ui)?;
    Ok((ui, prepared.into_root(None)))
}

fn bind_native_controls_inset(cx: &mut Context<'_>, window: &WindowHandle) -> Signal<bool> {
    let initial_csd = window.client_decorations();
    let initial_fullscreen = window.state().is_some_and(|state| state.fullscreen);
    let initial_inset = initial_csd && !initial_fullscreen;
    let traffic_light_inset = cx.signal(initial_inset);

    let inset_state = Rc::new(RefCell::new(TitlebarInsetState {
        client_decorations: initial_csd,
        fullscreen: initial_fullscreen,
        dirty: false,
        waker: None,
    }));

    let csd_state = inset_state.clone();
    window
        .observe_client_decorations(move |enabled| {
            let mut state = csd_state.borrow_mut();
            state.client_decorations = enabled;
            state.dirty = true;
            if let Some(waker) = state.waker.take() {
                waker.wake();
            }
        })
        .bind_to(cx);

    let win_state = inset_state.clone();
    window
        .observe_state(move |window_state| {
            let mut state = win_state.borrow_mut();
            state.fullscreen = window_state.fullscreen;
            state.dirty = true;
            if let Some(waker) = state.waker.take() {
                waker.wake();
            }
        })
        .bind_to(cx);

    cx.spawn(move |async_cx| async move {
        let mut current = initial_inset;
        loop {
            let next = std::future::poll_fn(|task_cx| {
                let mut state = inset_state.borrow_mut();
                if state.dirty {
                    state.dirty = false;
                    std::task::Poll::Ready(state.client_decorations && !state.fullscreen)
                } else {
                    state.waker = Some(task_cx.waker().clone());
                    std::task::Poll::Pending
                }
            })
            .await;
            if next != current {
                current = next;
                async_cx.set(traffic_light_inset, current)?;
            }
        }
    });

    traffic_light_inset
}

fn bind_window_insets(cx: &mut Context<'_>, window: &WindowHandle) -> Signal<WindowInsets> {
    #[derive(Default)]
    struct InsetSync {
        insets: WindowInsets,
        dirty: bool,
        waker: Option<Waker>,
    }

    let initial = window.insets().unwrap_or_default();
    let signal = cx.signal(initial);
    let sync = Rc::new(RefCell::new(InsetSync {
        insets: initial,
        dirty: false,
        waker: None,
    }));
    let observed = Rc::clone(&sync);
    window
        .observe_insets(move |insets| {
            let mut state = observed.borrow_mut();
            if state.insets != insets {
                state.insets = insets;
                state.dirty = true;
                if let Some(waker) = state.waker.take() {
                    waker.wake();
                }
            }
        })
        .bind_to(cx);

    cx.spawn(move |async_cx| async move {
        let mut current = initial;
        loop {
            let next = std::future::poll_fn(|task_cx| {
                let mut state = sync.borrow_mut();
                if state.dirty {
                    state.dirty = false;
                    std::task::Poll::Ready(state.insets)
                } else {
                    state.waker = Some(task_cx.waker().clone());
                    std::task::Poll::Pending
                }
            })
            .await;
            if next != current {
                current = next;
                async_cx.set(signal, current)?;
            }
        }
    });

    signal
}

fn page_index(route: Option<&str>) -> usize {
    PAGES
        .iter()
        .position(|(id, _)| Some(*id) == route)
        .unwrap_or(3)
}

fn set_page_title(window: &WindowHandle, index: usize) {
    if let Err(error) = window.set_title(&format!("Solor Gallery — {}", PAGES[index].1)) {
        log::warn!("Could not set the gallery title: {error}");
    }
}

fn uses_compact_shell(window: Option<&WindowHandle>) -> bool {
    !cfg!(all(target_arch = "wasm32", target_os = "unknown"))
        && window.is_some_and(|w| w.title_bar_controls() == TitleBarControls::None)
}

fn page_navigation(
    cx: &mut Context<'_>,
    theme: ThemeRuntime,
    window: Option<WindowHandle>,
) -> (Selection<{ PAGES.len() }>, Div) {
    let route = window.as_ref().and_then(|window| {
        window.current_route().unwrap_or_else(|error| {
            log::warn!("Could not read the gallery route: {error}");
            None
        })
    });
    let initial_page = page_index(route.as_deref());
    let pages = Selection::new(cx, initial_page, true);
    let current = cx.signal(solor::SharedString::from(PAGES[initial_page].0));
    if let Some(window) = &window {
        set_page_title(window, initial_page);
        let title_window = window.clone();
        if let Err(error) = window.on_route_changed(cx, move |cx, route| {
            let index = page_index(route.as_deref());
            for (i, choice) in pages.choices.into_iter().enumerate() {
                cx.set(choice.selected, i == index)?;
            }
            cx.set(current, PAGES[index].0.into())?;
            set_page_title(&title_window, index);
            Ok(())
        }) {
            log::warn!("Could not observe gallery navigation: {error}");
        }
    }
    let compact = uses_compact_shell(window.as_ref());
    let navigate = move |index: usize, cx: &mut Context<'_>| {
        if let Some(window) = &window {
            if let Err(error) = window.push_route(PAGES[index].0) {
                log::warn!("Could not navigate to the gallery page: {error}");
                return Ok(());
            }
            set_page_title(window, index);
        }
        cx.set(current, PAGES[index].0.into())?;
        pages.select(index, cx)
    };
    let buttons = if compact {
        let choices = PAGES
            .iter()
            .map(|&(id, label)| SelectOption::new(id, label))
            .collect();
        div().w(px(184.)).child(
            Select::new(current, choices)
                .full_width()
                .aria_label("Gallery section")
                .on_change(move |id, cx| navigate(page_index(Some(id.as_ref())), cx)),
        )
    } else {
        let rail_bg = design::themed_color(cx, theme, "surface");
        let caption_fg = design::themed_color(cx, theme, "foreground_secondary");
        let mut rail = div()
            .w(px(164.))
            .flex_shrink(0.)
            .items_stretch()
            .px(px(12.))
            .pt(px(24.))
            .gap(px(4.))
            .bg(rail_bg);
        for (index, (_, title)) in PAGES.iter().enumerate() {
            if index == 0 || index == 4 {
                rail = rail.child(
                    div()
                        .pt(px(if index == 0 { 0. } else { 20. }))
                        .pb(px(5.))
                        .px(px(12.))
                        .child(
                            label(
                                if index == 0 {
                                    "Applications"
                                } else {
                                    "Foundations"
                                },
                                12.,
                                18.,
                            )
                            .text_color(caption_fg),
                        ),
                );
            }
            let choice = pages.choices[index];
            let activate = navigate.clone();
            rail = rail.child(activation_button(
                div()
                    .h(px(40.))
                    .justify_center()
                    .px(px(14.))
                    .rounded(px(10.))
                    .bg(choice.background)
                    .text_color(choice.ink)
                    .child(label(title, 15., 20.)),
                None,
                move |cx| {
                    if *cx.read(choice.selected)? {
                        Ok(())
                    } else {
                        activate(index, cx)
                    }
                },
            ));
        }
        rail
    };
    (pages, buttons)
}

fn build_root(gallery: Gallery, window: Option<WindowHandle>) -> impl Render {
    let Gallery {
        #[cfg(feature = "media")]
        player,
        clipboard,
        ramp,
        patterns,
    } = gallery;
    component(move |cx| {
        #[cfg(feature = "media")]
        if window.is_some() || cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
            let player = player.clone();
            cx.spawn(move |_| async move {
                #[cfg(target_family = "wasm")]
                let session_id = "SolorGallery".to_owned();
                #[cfg(not(target_family = "wasm"))]
                let session_id = format!("SolorGallery.instance{}", std::process::id());
                if let Err(error) =
                    solor_media::system_controls::publish(&player, &session_id, "Solor Gallery")
                        .await
                {
                    log::warn!("Could not publish media controls: {error:#}");
                }
                Ok(())
            });
        }
        let theme = ThemeRuntime::default_in(cx);
        let widget_theme = WidgetThemeRuntime::new(cx, NeutralTheme::light());
        let design = design::DesignControls::new(cx, theme, widget_theme, window.clone());
        if let Some(handle) = &window {
            design.bind_window(cx, handle);
        }
        let compact = uses_compact_shell(window.as_ref());
        let insets = window.as_ref().map(|handle| bind_window_insets(cx, handle));
        let window_insets = insets.unwrap_or_else(|| cx.signal(WindowInsets::default()));
        let clipboard = clipboard.clone();
        let ramp = ramp.clone();
        let patterns = patterns.clone();
        #[cfg(feature = "media")]
        let player = player.clone();

        provide_widget_theme(
            widget_theme,
            provide_theme(
                theme,
                solor_widgets::provide_window_insets(
                    window_insets,
                    component(move |cx| {
                        let (pages, page_buttons) = page_navigation(cx, theme, window.clone());
                        let draft = cx.signal(solor::text::TextInputState::new(notes::FIRST_NOTE));
                        let note_clipboard = clipboard.clone();
                        let spacing = cx.signal(solor::SharedString::from("Natural"));
                        let sample_text = cx.signal(solor::text::TextInputState::new("Aa"));
                        let geometry = Selection::new(cx, 0, false);
                        let map = solor::GradientMap::from(ramp.clone());
                        let ramp_sig = cx.signal(ramp.clone());
                        let overlay = Selection::new(cx, 0, false);
                        let preview = Selection::new(cx, 0, false);
                        let alignment = Selection::new(cx, 1, false);

                        let surface_bg = design::themed_color(cx, theme, "surface");
                        let canvas_bg = design::themed_color(cx, theme, "canvas");
                        let fg = design::themed_color(cx, theme, "foreground");
                        let edge = design::themed_color(cx, theme, "edge");

                        let root = div().items_stretch().bg(canvas_bg).text_color(fg);
                        let controls = window.as_ref().map_or(
                            TitleBarControls::Application,
                            WindowHandle::title_bar_controls,
                        );
                        let mut rail = None;
                        let mut header = div()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .h(px(52.))
                            .px(px(16.))
                            .bg(surface_bg);
                        let mut shell = root;
                        let header_wrap = if compact {
                            header = header.child(brand()).child(page_buttons);
                            let mut wrap = div().items_stretch().bg(surface_bg);
                            if let Some(insets) = insets {
                                wrap = wrap
                                    .pt(Property::from_signal(insets, |i| {
                                        AbsoluteLength::from(i.effective().top)
                                    }))
                                    .pl(Property::from_signal(insets, |i| {
                                        AbsoluteLength::from(i.effective().left)
                                    }))
                                    .pr(Property::from_signal(insets, |i| {
                                        AbsoluteLength::from(i.effective().right)
                                    }));
                            }
                            wrap.child(header)
                        } else {
                            rail = Some(page_buttons);
                            let mut leading = div().flex_row().items_center().gap(px(12.));
                            if let (Some(handle), TitleBarControls::NativeLeading { inset }) =
                                (&window, controls)
                            {
                                leading = leading.child_when(
                                    bind_native_controls_inset(cx, handle),
                                    move || div().w(inset),
                                );
                            }
                            if controls != TitleBarControls::None {
                                header = header.window_drag_region();
                            }
                            header = header.child(leading.child(brand())).child(design.switch());
                            if controls == TitleBarControls::Application {
                                shell = shell.child(
                                    div()
                                        .flex_row()
                                        .items_stretch()
                                        .h(px(5.))
                                        .bg(surface_bg)
                                        .child(
                                            div()
                                                .w(px(14.))
                                                .window_resize_region(ResizeEdge::TopLeft),
                                        )
                                        .child(div().flex_1().window_resize_region(ResizeEdge::Top))
                                        .child(
                                            div()
                                                .w(px(14.))
                                                .window_resize_region(ResizeEdge::TopRight),
                                        ),
                                );
                            }
                            header
                        };
                        let divider_line = div().h(px(1.)).bg(edge);
                        let shell = shell.child(header_wrap).child(divider_line);
                        let root = div().flex_1().min_w(px(0.)).min_h(px(0.)).items_stretch();
                        #[cfg(feature = "media")]
                        let audio_clipboard = clipboard.clone();
                        #[cfg(feature = "media")]
                        let root = root.child_when(pages.choices[0].selected, {
                            let player = player.clone();
                            move || {
                                let audio_clipboard = audio_clipboard.clone();
                                let player = player.clone();
                                component(move |cx| {
                                    let sections = Selection::new(cx, 0, false);
                                    div()
                                        .flex_1()
                                        .items_stretch()
                                        .child(
                                            div()
                                                .px(px(if compact { 14. } else { 22. }))
                                                .pt(px(12.))
                                                .child(sections.buttons(["Files", "Audio"])),
                                        )
                                        .child_when(sections.choices[0].selected, move || {
                                            files::file_drop(compact)
                                        })
                                        .child_when(sections.choices[1].selected, move || {
                                            audio::page(
                                                player.clone(),
                                                audio_clipboard.clone(),
                                                compact,
                                            )
                                        })
                                })
                            }
                        });
                        #[cfg(not(feature = "media"))]
                        let root = root.child_when(pages.choices[0].selected, move || {
                            files::file_drop(compact)
                        });
                        let root = root
                            .child_when(pages.choices[1].selected, move || lists::palette(compact))
                            .child_when(pages.choices[2].selected, move || {
                                markets::market(controls == TitleBarControls::None)
                            })
                            .child_when(pages.choices[3].selected, move || {
                                notes::notebook(draft, note_clipboard.clone(), compact)
                            })
                            .child_when(pages.choices[4].selected, {
                                let clipboard = clipboard.clone();
                                move || {
                                    specimen_view(specimens::typography(
                                        spacing,
                                        sample_text,
                                        clipboard.clone(),
                                        compact,
                                    ))
                                }
                            })
                            .child_when(pages.choices[5].selected, {
                                let patterns = patterns.clone();
                                move || {
                                    specimen_view(specimens::paint(
                                        geometry,
                                        overlay,
                                        preview,
                                        ramp_sig,
                                        patterns.clone(),
                                        map.clone(),
                                        compact,
                                    ))
                                }
                            })
                            .child_when(pages.choices[6].selected, move || {
                                specimen_view(specimens::layout(alignment, compact))
                            })
                            .child_when(pages.choices[7].selected, {
                                let design = design.clone();
                                move || specimen_view(design::page(design.clone(), compact))
                            });
                        let mut body = div().flex_row().flex_1().min_h(px(0.)).items_stretch();
                        if compact && let Some(insets) = insets {
                            body = body
                                .pl(Property::from_signal(insets, |i| {
                                    AbsoluteLength::from(i.effective().left)
                                }))
                                .pr(Property::from_signal(insets, |i| {
                                    AbsoluteLength::from(i.effective().right)
                                }))
                                .pb(Property::from_signal(insets, |i| {
                                    AbsoluteLength::from(i.effective().bottom)
                                }));
                        }
                        if let Some(rail) = rail {
                            body = body.child(rail);
                        }
                        shell.child(body.child(root))
                    }),
                ),
            ),
        )
    })
}

fn specimen_view(content: impl IntoElement) -> ScrollArea {
    ScrollArea::new(
        div()
            .w_full()
            .max_w(px(1080.))
            .self_center()
            .items_stretch()
            .child(content),
    )
    .w_full()
    .flex_1()
    .mode(ScrollbarMode::Overlay)
    .visibility(ScrollbarVisibility::Hover)
}

fn page(
    title: &'static str,
    control: Div,
    sample: impl IntoElement,
    details: Div,
    compact: bool,
) -> Div {
    div()
        .items_stretch()
        .p(px(if compact { 14.0 } else { 22.0 }))
        .gap(px(14.0))
        .child(
            label(
                title,
                if compact { 28.0 } else { 33.0 },
                if compact { 36.0 } else { 44.0 },
            )
            .letter_spacing(px(-1.3)),
        )
        .child(control)
        .child(sample)
        .child(details)
}

fn control(caption: &'static str, buttons: Div) -> Div {
    div()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap(px(12.0))
        .child(component(move |cx| {
            label(caption, 13.0, 20.0).text_color(theme_color(cx, "foreground_secondary", MUTED))
        }))
        .child(buttons)
}

fn stage(fill: impl Into<solor::style::Background>) -> Div {
    div()
        .items_stretch()
        .justify_center()
        .h(px(208.0))
        .rounded(px(16.0))
        .bg(fill)
        .overflow_hidden()
}

fn details(title: &'static str, body: Div) -> Div {
    div()
        .items_stretch()
        .gap(px(8.0))
        .child(label(title, 17.0, 26.0))
        .child(rule())
        .child(body)
}
