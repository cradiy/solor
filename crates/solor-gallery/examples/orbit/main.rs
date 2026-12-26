//! A retained, interactive atlas. Run with cargo run -p solor-gallery --example orbit.
mod art;

use solor::platform::{InsetHandling, SystemBarAppearance, SystemBarStyle};
use solor::{
    Div, Label, NavigationStack, PageDrag, SharedString, Signal, Styled, Svg, SvgAsset, Ui,
    component, div, px, rgb, style::Transform, svg, text, text::TextInputState,
};
use solor_neutral::NeutralTheme;
use solor_platform::{WindowOptions, run_window_with};
use solor_widgets::{
    Slider, SliderRange, Switch, TextArea, WidgetThemeRuntime, provide_widget_theme,
};
use std::rc::Rc;

const BASE: u32 = 0x0d0e19;
const PANEL: u32 = 0x1a1c2d;
const INK: u32 = 0xf6f5ff;
const MUTED: u32 = 0xa7aac4;
const ACCENT: u32 = 0xc2b4ff;

struct World {
    name: &'static str,
    kind: &'static str,
    orbit: &'static str,
    moons: u8,
    colors: [u32; 3],
}

const WORLDS: [World; 8] = [
    World {
        name: "Vesper",
        kind: "Ringed giant",
        orbit: "5.8 AU",
        moons: 21,
        colors: [0xfff4ca, 0xf8a36d, 0x9d4568],
    },
    World {
        name: "Nereid",
        kind: "Ocean world",
        orbit: "1.2 AU",
        moons: 2,
        colors: [0xc9ffff, 0x32cace, 0x2541ac],
    },
    World {
        name: "Rusk",
        kind: "Rocky desert",
        orbit: "0.8 AU",
        moons: 0,
        colors: [0xffd6b1, 0xeb6955, 0x812044],
    },
    World {
        name: "Iona",
        kind: "Ice giant",
        orbit: "8.4 AU",
        moons: 14,
        colors: [0xe6deff, 0x9d8bfc, 0x5333a1],
    },
    World {
        name: "Ciel",
        kind: "Gas giant",
        orbit: "3.9 AU",
        moons: 35,
        colors: [0xdbfcff, 0x6bb4ff, 0x3945a3],
    },
    World {
        name: "Orin",
        kind: "Dwarf planet",
        orbit: "12.6 AU",
        moons: 1,
        colors: [0xfffadf, 0xc3baca, 0x624c6c],
    },
    World {
        name: "Silva",
        kind: "Cloud world",
        orbit: "1.7 AU",
        moons: 3,
        colors: [0xe1ffc3, 0x6bd5a3, 0x186580],
    },
    World {
        name: "Lyra",
        kind: "Ice giant",
        orbit: "10.1 AU",
        moons: 18,
        colors: [0xffdaed, 0xef81ba, 0x773498],
    },
];

#[derive(Clone, Copy)]
enum Page {
    Home,
    Saved,
    Planet(usize),
    Station(usize),
    Journal(usize),
}

#[derive(Clone)]
struct Atlas {
    nav: NavigationStack<Page>,
    planets: Rc<[SvgAsset]>,
    sky: SvgAsset,
    saved: Signal<[bool; WORLDS.len()]>,
    notes: [Signal<SharedString>; WORLDS.len()],
}

fn row() -> Div {
    div()
        .flex_row()
        .items_center()
        .justify_between()
        .flex_shrink(0.)
}

fn page() -> Div {
    div()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .items_stretch()
        .bg(rgb(BASE))
        .text_color(rgb(INK))
        .p(px(18.))
        .gap(px(16.))
}

fn list() -> Div {
    div()
        .flex_1()
        .min_h(px(0.))
        .flex_col()
        .items_stretch()
        .overflow_y_scroll()
}

fn title(name: &'static str) -> Label {
    text(name).text_size(px(23.)).font_weight(650)
}

fn caption(name: &'static str) -> Label {
    text(name).text_size(px(14.)).text_color(rgb(MUTED))
}

fn pill() -> Div {
    row()
        .justify_center()
        .rounded(px(24.))
        .px(px(17.))
        .h(px(44.))
        .bg(rgb(PANEL))
        .text_color(rgb(ACCENT))
        .font_weight(600)
        .text_size(px(15.))
}

fn primary(label: &'static str) -> Div {
    pill()
        .bg(rgb(ACCENT))
        .text_color(rgb(BASE))
        .child(text(label))
}

impl Atlas {
    fn back(&self) -> Div {
        let nav = self.nav;
        pill()
            .child(text("‹  Back"))
            .on_click(move |cx| nav.pop(cx))
    }

    fn header(&self, name: &'static str) -> Div {
        row().child(self.back()).child(caption(name))
    }

    fn planet(&self, i: usize, height: f32) -> Svg {
        svg(self.planets[i].clone())
            .preserve_colors()
            .w(px(height * 1.27))
            .h(px(height))
    }

    fn sky(&self, i: usize) -> Div {
        div()
            .h(px(208.))
            .flex_shrink(0.)
            .items_center()
            .justify_center()
            .rounded(px(24.))
            .bg(rgb(0x191931))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .inset(px(0.))
                    .items_center()
                    .justify_center()
                    .child(
                        svg(self.sky.clone())
                            .preserve_colors()
                            .w(px(340.))
                            .h(px(208.)),
                    ),
            )
            .child(self.planet(i, 208.))
    }

    fn entry(&self, i: usize) -> Div {
        let w = &WORLDS[i];
        let nav = self.nav;
        row()
            .h(px(82.))
            .gap(px(10.))
            .child(self.planet(i, 57.))
            .child(
                div()
                    .flex_1()
                    .gap(px(3.))
                    .child(text(w.name).font_weight(600).text_size(px(18.)))
                    .child(caption(w.kind)),
            )
            .child(caption(w.orbit))
            .child(text("›").text_size(px(23.)).text_color(rgb(ACCENT)))
            .on_click(move |cx| nav.push(Page::Planet(i), cx))
    }

    fn home(&self) -> Div {
        let nav = self.nav;
        page()
            .child(
                row()
                    .child(text("Orbit").text_size(px(32.)).font_weight(750))
                    .child(
                        pill()
                            .child(text(self.saved.map(|s| {
                                SharedString::from(format!(
                                    "Saved   {}",
                                    s.iter().filter(|&&b| b).count()
                                ))
                            })))
                            .on_click(move |cx| nav.push(Page::Saved, cx)),
                    ),
            )
            .child(
                list()
                    .gap(px(12.))
                    .child(
                        div()
                            .gap(px(12.))
                            .items_stretch()
                            .flex_shrink(0.)
                            .child(self.sky(0))
                            .child(
                                row()
                                    .child(
                                        div()
                                            .gap(px(2.))
                                            .child(caption("Featured world"))
                                            .child(title(WORLDS[0].name)),
                                    )
                                    .child(primary("Explore  →")),
                            )
                            .on_click(move |cx| nav.push(Page::Planet(0), cx)),
                    )
                    .child(
                        row()
                            .pt(px(16.))
                            .child(title("Star atlas"))
                            .child(caption("08 worlds")),
                    )
                    .children((0..WORLDS.len()).map(|i| self.entry(i))),
            )
    }

    fn saved(&self) -> Div {
        page()
            .child(self.header("Collection"))
            .child(title("Saved worlds"))
            .child_when(self.saved.map(|s| !s.contains(&true)), || {
                caption("Save a world to find it here.")
            })
            .child(list().children((0..WORLDS.len()).map(|i| {
                let atlas = self.clone();
                div()
                    .items_stretch()
                    .flex_shrink(0.)
                    .child_when(self.saved.map(move |s| s[i]), move || atlas.entry(i))
            })))
    }

    fn detail(&self, i: usize) -> Div {
        let nav = self.nav;
        let saved = self.saved;
        let world = &WORLDS[i];
        page()
            .child(
                row().child(self.back()).child(
                    pill()
                        .child(text(
                            saved.map(move |s| if s[i] { "★  Saved" } else { "☆  Save" }),
                        ))
                        .on_click(move |cx| cx.update(saved, |s| s[i] = !s[i])),
                ),
            )
            .child(self.sky(i))
            .child(
                row()
                    .child(text(world.name).font_weight(700).text_size(px(32.)))
                    .child(caption(world.kind)),
            )
            .child(
                list()
                    .gap(px(16.))
                    .child(
                        row().bg(rgb(PANEL)).rounded(px(18.)).p(px(16.)).children(
                            [
                                ("Orbit", world.orbit.to_string()),
                                ("Moons", world.moons.to_string()),
                                ("Sector", format!("A–0{}", i + 1)),
                            ]
                            .map(|(key, value)| {
                                div()
                                    .gap(px(6.))
                                    .child(caption(key))
                                    .child(text(value).font_weight(600).text_size(px(18.)))
                            }),
                        ),
                    )
                    .child(
                        primary("Open observatory  →")
                            .on_click(move |cx| nav.push(Page::Station(i), cx)),
                    )
                    .child(
                        pill()
                            .child(text(self.notes[i].map(|n| {
                                if n.is_empty() {
                                    "Add field note"
                                } else {
                                    "Edit field note"
                                }
                            })))
                            .on_click(move |cx| nav.push(Page::Journal(i), cx)),
                    )
                    .child_when(self.notes[i].map(|n| !n.is_empty()), {
                        let note = self.notes[i];
                        move || text(note).text_color(rgb(MUTED)).truncate()
                    })
                    .child(title("Nearby worlds"))
                    .child(
                        div()
                            .flex_row()
                            .flex_shrink(0.)
                            .gap(px(10.))
                            .overflow_x_scroll()
                            .children((1..WORLDS.len()).map(|offset| {
                                let j = (i + offset) % WORLDS.len();
                                div()
                                    .items_center()
                                    .w(px(112.))
                                    .flex_shrink(0.)
                                    .py(px(10.))
                                    .rounded(px(18.))
                                    .bg(rgb(PANEL))
                                    .child(self.planet(j, 72.))
                                    .child(text(WORLDS[j].name))
                                    .on_click(move |cx| nav.replace(Page::Planet(j), cx))
                            })),
                    ),
            )
    }

    fn station(&self, i: usize) -> Div {
        let nav = self.nav;
        let planet = self.planets[i].clone();
        page()
            .child(self.header(WORLDS[i].name))
            .child(title("Observatory"))
            .child(component(move |cx| {
                let zoom = cx.signal(1.6_f64);
                let range = SliderRange::new(1., 3., None).expect("valid zoom range");
                let reticle = cx.signal(true);
                div()
                    .flex_1()
                    .items_stretch()
                    .gap(px(18.))
                    .child(
                        div()
                            .h(px(266.))
                            .bg(rgb(0x050610))
                            .rounded(px(30.))
                            .overflow_hidden()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(196.))
                                    .h(px(154.))
                                    .transform(zoom.map(|z| {
                                        Rc::<[Transform]>::from([Transform::Scale(
                                            *z as f32, *z as f32,
                                        )])
                                    }))
                                    .child(svg(planet.clone()).preserve_colors().w_full().h_full()),
                            )
                            .child_when(reticle, || {
                                div()
                                    .absolute()
                                    .inset(px(0.))
                                    .items_center()
                                    .justify_center()
                                    .child(text("+").text_size(px(35.)).text_color(rgb(0xffffff)))
                            }),
                    )
                    .child(
                        list()
                            .gap(px(18.))
                            .child(
                                row().child(caption("Magnification")).child(text(
                                    zoom.map(|z| SharedString::from(format!("{z:.1}×"))),
                                )),
                            )
                            .child(Slider::new(zoom).range(range))
                            .child(Switch::new(reticle).label("Show crosshair"))
                            .child(
                                primary("Field journal  →")
                                    .on_click(move |cx| nav.push(Page::Journal(i), cx)),
                            )
                            .child(
                                pill()
                                    .child(text("Return to atlas"))
                                    .on_click(move |cx| nav.pop_to_root(cx)),
                            ),
                    )
            }))
    }

    fn journal(&self, i: usize) -> Div {
        let nav = self.nav;
        let note = self.notes[i];
        let saved = self.saved;
        page()
            .child(self.header("Field journal"))
            .child(
                row()
                    .child(title(WORLDS[i].name))
                    .child(self.planet(i, 70.)),
            )
            .child(component(move |cx| {
                let draft = cx.signal(TextInputState::new(
                    cx.read(note).expect("mounted note").as_ref(),
                ));
                list()
                    .gap(px(16.))
                    .child(caption("Observation"))
                    .child(
                        TextArea::new(draft)
                            .full_width(true)
                            .rows(4)
                            .placeholder("Describe the view…"),
                    )
                    .child(primary("Save observation").on_click(move |cx| {
                        let value = SharedString::from(cx.read(draft)?.text().trim().to_owned());
                        cx.set(note, value)?;
                        cx.update(saved, |s| s[i] = true)?;
                        nav.pop(cx)
                    }))
                    .child(caption("Saving also adds this world to your collection."))
            }))
    }
}

#[solor_platform::main]
fn main() -> anyhow::Result<()> {
    let planets = WORLDS
        .iter()
        .enumerate()
        .map(|(i, w)| art::planet(w.colors, i))
        .collect::<anyhow::Result<Rc<[_]>>>()?;
    let sky = art::sky()?;
    let options = WindowOptions::new("Orbit")
        .size(px(412.), px(820.))
        .inset_handling(InsetHandling::Application);
    run_window_with(options, Ui::new(), move |window| {
        let _ = window.set_system_bar_appearance(SystemBarAppearance {
            status: SystemBarStyle::Light,
            navigation: SystemBarStyle::Light,
        });
        component(move |cx| {
            let insets = solor_gallery::bind_window_insets(cx, &window);
            let theme = WidgetThemeRuntime::new(cx, NeutralTheme::dark());
            let nav = cx
                .navigation_stack_with_transition(Page::Home, solor_effects::page_slide)
                .drag_back(PageDrag::Right);
            let atlas = Atlas {
                nav,
                planets: planets.clone(),
                sky: sky.clone(),
                saved: cx.signal([false, true, false, false, true, false, false, false]),
                notes: std::array::from_fn(|_| cx.signal(SharedString::from(""))),
            };
            provide_widget_theme(
                theme,
                div()
                    .w_full()
                    .h_full()
                    .bg(rgb(BASE))
                    .pt(insets.map(|s| s.effective().top))
                    .pb(insets.map(|s| s.effective().bottom))
                    .pl(insets.map(|s| s.effective().left))
                    .pr(insets.map(|s| s.effective().right))
                    .child(
                        nav.host(move |&route| match route {
                            Page::Home => atlas.home(),
                            Page::Saved => atlas.saved(),
                            Page::Planet(i) => atlas.detail(i),
                            Page::Station(i) => atlas.station(i),
                            Page::Journal(i) => atlas.journal(i),
                        })
                        .w_full()
                        .h_full(),
                    ),
            )
        })
    })
}
