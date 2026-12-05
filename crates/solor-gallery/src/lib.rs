//! Interactive specimens of Solor typography, fills and layout.
#[cfg(feature = "media")]
mod audio;
mod files;
mod lists;
mod markets;
mod specimens;
mod tone_sheet;
mod transitions;

use anyhow::Result;
use solor::{
    Context, Div, Fill, Gradient, IntoElement, Render, ResizeEdge, Rgba, Signal, Styled,
    TooltipStyle, Ui, checkerboard,
    clipboard::Clipboard,
    color_stop, component, diagonal_stripes, div,
    keyboard::{Key, KeyBinding},
    layout::{Origin, Size},
    linear_gradient,
    platform::WindowHandle,
    px, rgb, rgba, text,
};
use std::{cell::RefCell, rc::Rc, task::Waker};

const PAPER: Rgba = rgb(0xf8f7f2);
const INK: Rgba = rgb(0x252e29);
const MUTED: Rgba = rgb(0x526058);
const LINE: Rgba = rgb(0xd7dbd2);
const CITRON: Rgba = rgb(0xe0efa3);
const PAGES: [(&str, &str); 6] = [
    ("files", "Files"),
    ("lists", "Lists"),
    ("markets", "Markets"),
    ("typography", "Typography"),
    ("paint", "Paint"),
    ("layout", "Layout"),
];

fn label(value: &'static str, size: f32, leading: f32) -> impl IntoElement + Styled {
    text(value)
        .text_size(px(size))
        .line_height(px(leading))
        .whitespace_nowrap()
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

fn rule() -> Div {
    div().h(px(1.0)).bg(LINE)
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
    colors: [(Rgba, Rgba); 2],
}

impl<const N: usize> Selection<N> {
    fn new(cx: &mut Context<'_>, initial: usize, dark: bool) -> Self {
        let colors = if dark {
            [(INK, PAPER), (CITRON, INK)]
        } else {
            [(rgb(0xedeee7), INK), (INK, PAPER)]
        };
        let choices = std::array::from_fn(|i| {
            let selected = i == initial;
            let (background, ink) = colors[usize::from(selected)];
            Choice {
                selected: cx.signal(selected),
                background: cx.signal(background),
                ink: cx.signal(ink),
            }
        });
        Self { choices, colors }
    }

    fn flags(self) -> [Signal<bool>; N] {
        self.choices.map(|choice| choice.selected)
    }

    fn select(self, index: usize, cx: &mut Context<'_>) -> Result<()> {
        for (choice, selected, (bg, ink)) in self.values(index) {
            if *cx.read(choice.selected)? != selected {
                cx.set(choice.selected, selected)?;
                cx.set(choice.background, bg)?;
                cx.set(choice.ink, ink)?;
            }
        }
        Ok(())
    }

    fn values(self, index: usize) -> impl Iterator<Item = (Choice, bool, (Rgba, Rgba))> {
        self.choices
            .into_iter()
            .enumerate()
            .map(move |(i, choice)| {
                let selected = i == index;
                (choice, selected, self.colors[usize::from(selected)])
            })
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

fn brand() -> Div {
    let mark = div()
        .size(px(26.0))
        .rounded(px(8.0))
        .bg(CITRON)
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .children(
            [8.0, 14.0, 8.0].map(|width| div().w(px(width)).h(px(2.5)).rounded(px(2.0)).bg(INK)),
        );
    activation_button(
        div()
            .flex_row()
            .gap(px(9.0))
            .items_center()
            .tooltip("Open the Solor repository")
            .child(mark)
            .child(label("Solor", 19.0, 24.0).text_color(PAPER)),
        Some(CITRON),
        |cx| {
            cx.spawn(|_| async {
                solor_platform::open_url("https://github.com/cradiy/solor").await
            });
            Ok(())
        },
    )
}

fn header_button(title: &'static str, hint: &'static str, cx: &mut Context<'_>) -> Div {
    let background = cx.signal(Fill::from(MUTED));
    div()
        .h(px(30.0))
        .px(px(10.0))
        .justify_center()
        .rounded(px(8.0))
        .bg(background)
        .on_hover(move |inside, cx| {
            cx.set(
                background,
                Fill::from(if inside { rgb(0x687970) } else { MUTED }),
            )
        })
        .cursor_pointer()
        .tooltip(hint)
        .text_color(PAPER)
        .child(label(title, 13.0, 18.0))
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
        ui.set_tooltip_style(TooltipStyle {
            background: INK.into(),
            text_color: PAPER,
            ..TooltipStyle::default()
        })?;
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

    /// Consumes the prepared gallery into an unmounted root component, adapting the header
    /// for integrated macOS titlebars when a host window handle is supplied on macOS.
    pub fn into_root(self, window: Option<WindowHandle>) -> impl Render {
        let mac_titlebar = cfg!(target_os = "macos") && window.is_some();
        build_root(self, window, mac_titlebar)
    }
}

/// Configures the supplied UI and creates the gallery's unmounted root component.
pub fn gallery(ui: Ui) -> Result<(Ui, impl Render)> {
    let (ui, prepared) = Gallery::prepare(ui)?;
    Ok((ui, prepared.into_root(None)))
}

fn bind_traffic_light_inset(cx: &mut Context<'_>, window: &WindowHandle) -> Signal<bool> {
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

fn page_navigation(
    cx: &mut Context<'_>,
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
    if let Some(window) = &window {
        set_page_title(window, initial_page);
        let title_window = window.clone();
        if let Err(error) = window.on_route_changed(cx, move |cx, route| {
            let index = page_index(route.as_deref());
            for (choice, selected, (bg, ink)) in pages.values(index) {
                cx.set(choice.selected, selected)?;
                cx.set(choice.background, bg)?;
                cx.set(choice.ink, ink)?;
            }
            set_page_title(&title_window, index);
            Ok(())
        }) {
            log::warn!("Could not observe gallery navigation: {error}");
        }
    }
    let buttons = pages.buttons_on_select(PAGES.map(|(_, label)| label), move |index, cx| {
        if let Some(window) = &window {
            if let Err(error) = window.push_route(PAGES[index].0) {
                log::warn!("Could not navigate to the gallery page: {error}");
                return Ok(());
            }
            set_page_title(window, index);
        }
        pages.select(index, cx)
    });
    (pages, buttons)
}

fn build_root(gallery: Gallery, window: Option<WindowHandle>, mac_titlebar: bool) -> impl Render {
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
        let (pages, page_buttons) = page_navigation(cx, window.clone());
        let spacing = Selection::new(cx, 1, false);
        let sample_text = cx.signal(solor::text::TextInputState::new("Aa"));
        let geometry = Selection::new(cx, 0, false);
        let map = solor::GradientMap::from(ramp.clone());
        let ramp = cx.signal(ramp);
        let overlay = Selection::new(cx, 0, false);
        let preview = Selection::new(cx, 0, false);
        let alignment = Selection::new(cx, 1, false);

        let root = div().items_stretch().bg(PAPER).text_color(INK);
        let root = if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
            root.child(
                div()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .bg(INK)
                    .px(px(18.0))
                    .h(px(58.0))
                    .child(brand())
                    .child(page_buttons),
            )
        } else if mac_titlebar {
            let traffic_light_inset = window
                .as_ref()
                .map(|handle| bind_traffic_light_inset(cx, handle))
                .unwrap_or_else(|| cx.signal(false));
            let header = div()
                .window_drag_region()
                .flex_row()
                .items_center()
                .justify_between()
                .bg(INK)
                .px(px(18.0))
                .h(px(52.0))
                .child(
                    div()
                        .flex_row()
                        .items_center()
                        .child_when(traffic_light_inset, || div().w(px(70.0)))
                        .child(
                            div()
                                .flex_row()
                                .items_center()
                                .gap(px(12.0))
                                .child(brand())
                                .child(
                                    header_button(
                                        "Toggle frame",
                                        "Show or hide the native window frame",
                                        cx,
                                    )
                                    .window_decorations_toggle(),
                                ),
                        ),
                )
                .child(page_buttons);
            root.child(header)
        } else {
            let header = div()
                .window_drag_region()
                .flex_row()
                .items_center()
                .justify_between()
                .bg(INK)
                .px(px(18.0))
                .h(px(53.0))
                .child(
                    div()
                        .flex_row()
                        .items_center()
                        .gap(px(16.0))
                        .child(brand())
                        .child(
                            header_button(
                                "Toggle frame",
                                "Show or hide the native window frame",
                                cx,
                            )
                            .window_decorations_toggle(),
                        ),
                )
                .child(
                    div()
                        .flex_row()
                        .items_center()
                        .gap(px(14.0))
                        .child(page_buttons)
                        .child(
                            header_button("Close", "Close this window", cx).window_close_button(),
                        ),
                );
            root.child(
                div()
                    .flex_row()
                    .items_stretch()
                    .bg(INK)
                    .h(px(5.0))
                    .child(div().w(px(14.0)).window_resize_region(ResizeEdge::TopLeft))
                    .child(div().flex_1().window_resize_region(ResizeEdge::Top))
                    .child(div().w(px(14.0)).window_resize_region(ResizeEdge::TopRight)),
            )
            .child(header)
        };

        #[cfg(feature = "media")]
        let audio_clipboard = clipboard.clone();
        #[cfg(feature = "media")]
        let root = root.child_when(pages.choices[0].selected, move || {
            let audio_clipboard = audio_clipboard.clone();
            let player = player.clone();
            component(move |cx| {
                let sections = Selection::new(cx, 0, false);
                div()
                    .flex_1()
                    .items_stretch()
                    .child(
                        div()
                            .px(px(22.))
                            .pt(px(12.))
                            .child(sections.buttons(["Files", "Audio"])),
                    )
                    .child_when(sections.choices[0].selected, files::file_drop)
                    .child_when(sections.choices[1].selected, move || {
                        audio::page(player.clone(), audio_clipboard.clone())
                    })
            })
        });
        #[cfg(not(feature = "media"))]
        let root = root.child_when(pages.choices[0].selected, files::file_drop);
        root.child_when(pages.choices[1].selected, lists::palette)
            .child_when(pages.choices[2].selected, markets::market)
            .child_when(pages.choices[3].selected, move || {
                specimens::typography(spacing, sample_text, &clipboard)
            })
            .child_when(pages.choices[4].selected, move || {
                specimens::paint(geometry, overlay, preview, ramp, &patterns, map.clone())
            })
            .child_when(pages.choices[5].selected, move || {
                specimens::layout(alignment)
            })
    })
}

fn page(title: &'static str, control: Div, sample: impl IntoElement, details: Div) -> Div {
    div()
        .items_stretch()
        .p(px(22.0))
        .gap(px(14.0))
        .child(label(title, 33.0, 44.0).letter_spacing(px(-1.3)))
        .child(control)
        .child(sample)
        .child(details)
}

fn control(caption: &'static str, buttons: Div) -> Div {
    div()
        .flex_row()
        .items_center()
        .gap(px(12.0))
        .child(label(caption, 13.0, 20.0).text_color(MUTED))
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
