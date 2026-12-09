//! Size presets of the neutral design pack.
use std::collections::BTreeMap;

use solor::px;

use crate::style::{ComponentStyles, ControlSize, PartName, StylePatch, WidgetStyled};

fn part(name: &str) -> PartName {
    PartName(name.into())
}

#[derive(Clone, Copy, PartialEq)]
enum ProgressShape {
    Bar,
    Ring,
}

/// Builds the patch for one preset, or `None` when it keeps the base geometry.
type Preset = fn(ControlSize) -> Option<StylePatch>;

/// Inserts the neutral size presets into their recipes.
pub(super) fn insert_sizes(styles: &mut ComponentStyles) {
    let presets: [(&str, Preset); 37] = [
        ("button", |size| Some(control(size))),
        ("input", |size| Some(control(size))),
        ("textarea", |size| Some(control(size))),
        ("combobox", |size| Some(control(size))),
        ("select", |size| Some(control(size))),
        ("progress", |size| progress_shapes(size, ProgressShape::Bar)),
        ("progress_ring", |size| {
            progress_shapes(size, ProgressShape::Ring)
        }),
        ("breadcrumb", |size| breadcrumb(size)),
        ("menu", |size| menu(Some(size))),
        ("date_picker", |size| date_picker(Some(size))),
        ("color_picker", |size| color_picker(size)),
        ("tabs", |size| tabs(size)),
        ("drawer", |size| drawer(Some(size))),
        ("table", |size| table(size)),
        ("avatar", |size| avatar(size)),
        ("tag", |size| tag(size)),
        ("badge", |size| badge(Some(size))),
        ("tags_input", |size| tags_input(size)),
        ("segmented", |size| segmented(size)),
        ("dialog", |size| dialog(Some(size))),
        ("radio", |size| radio(size)),
        ("alert", |size| alert(size)),
        ("pagination", |size| pagination(size)),
        ("slider", |size| slider(size)),
        ("title_bar", |size| title_bar(Some(size))),
        ("toast", |size| toast(Some(size))),
        ("disclosure", |size| disclosure(size)),
        ("accordion", |size| accordion(size)),
        ("scroll_area", |size| scroll_area(Some(size))),
        ("popover", |size| popover(Some(size))),
        ("tree_view", |size| tree_view(size)),
        ("empty_state", |size| empty_state(size)),
        ("skeleton", |size| skeleton(size)),
        ("switch", |size| switch(size)),
        ("tab_strip", |size| tab_strip(Some(size))),
        ("number_input", |size| number_input(size)),
        ("checkbox", |size| checkbox(size)),
    ];
    for (name, preset) in presets {
        let Some(recipe) = styles.recipes.get_mut(name) else {
            continue;
        };
        recipe.sizes = BTreeMap::from_iter(
            ControlSize::ALL
                .into_iter()
                .filter_map(|size| preset(size).map(|patch| (size, patch)))
                .filter(|(_, patch)| !patch.is_empty()),
        );
    }
}

fn control(size: ControlSize) -> StylePatch {
    match size {
        ControlSize::Sm => StylePatch::default()
            .h(px(28.0))
            .px(px(11.0))
            .gap(px(6.0))
            .text_size(px(12.5))
            .rounded(px(6.0)),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .h(px(44.0))
            .px(px(20.0))
            .gap(px(10.0))
            .text_size(px(15.5))
            .rounded(px(10.0)),
    }
}

fn progress_shapes(size: ControlSize, shape: ProgressShape) -> Option<StylePatch> {
    match (shape, size) {
        (ProgressShape::Bar, ControlSize::Sm) => Some(
            StylePatch::default()
                .part(PartName("track".into()), |s| s.h(px(4.0)))
                .part(PartName("label".into()), |s| s.text_size(px(11.5))),
        ),
        (ProgressShape::Bar, ControlSize::Md) => None,
        (ProgressShape::Bar, ControlSize::Lg) => Some(
            StylePatch::default()
                .part(PartName("track".into()), |s| s.h(px(10.0)))
                .part(PartName("label".into()), |s| s.text_size(px(14.0))),
        ),
        (ProgressShape::Ring, ControlSize::Sm) => Some(
            StylePatch::default()
                .w(px(36.0))
                .h(px(36.0))
                .part(PartName("track".into()), |s| s.h(px(3.5)))
                .part(PartName("label".into()), |s| s.text_size(px(10.5))),
        ),
        (ProgressShape::Ring, ControlSize::Md) => None,
        (ProgressShape::Ring, ControlSize::Lg) => Some(
            StylePatch::default()
                .w(px(68.0))
                .h(px(68.0))
                .part(PartName("track".into()), |s| s.h(px(6.5)))
                .part(PartName("label".into()), |s| s.text_size(px(15.0))),
        ),
    }
}

fn breadcrumb(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(2.0))
                .part(PartName("item".into()), |s| {
                    s.h(px(22.0)).px(px(5.0)).text_size(px(12.0))
                })
                .part(PartName("current".into()), |s| {
                    s.h(px(22.0)).px(px(5.0)).text_size(px(12.0))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.h(px(22.0)).min_w(px(22.0)).text_size(px(12.0))
                })
                .part(PartName("separator".into()), |s| s.text_size(px(11.0)))
                .part(PartName("icon".into()), |s| s.w(px(12.0)).h(px(12.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(6.0))
                .part(PartName("item".into()), |s| {
                    s.h(px(30.0)).px(px(8.0)).text_size(px(14.5))
                })
                .part(PartName("current".into()), |s| {
                    s.h(px(30.0)).px(px(8.0)).text_size(px(14.5))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.h(px(30.0)).min_w(px(30.0)).text_size(px(14.0))
                })
                .part(PartName("separator".into()), |s| s.text_size(px(13.5)))
                .part(PartName("icon".into()), |s| s.w(px(16.0)).h(px(16.0))),
        ),
    }
}

fn menu(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .min_w(px(160.0))
            .part(part("popup"), |s| s.min_w(px(160.0)).p(px(3.0)))
            .part(part("item"), |s| {
                s.min_h(px(26.0))
                    .px(px(8.0))
                    .py(px(3.0))
                    .gap(px(6.0))
                    .text_size(px(13.0))
            })
            .part(part("label"), |s| s.text_size(px(13.0)))
            .part(part("shortcut"), |s| s.text_size(px(11.0)))
            .part(part("icon"), |s| s.w(px(13.0)).h(px(13.0)))
            .part(part("indicator"), |s| s.w(px(12.0)).h(px(12.0)))
            .part(part("chevron"), |s| s.w(px(12.0)).h(px(12.0)))
            .part(part("section"), |s| {
                s.px(px(8.0)).pt(px(4.0)).pb(px(2.0)).text_size(px(10.5))
            }),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .min_w(px(210.0))
            .part(part("popup"), |s| s.min_w(px(210.0)).p(px(6.0)))
            .part(part("item"), |s| {
                s.min_h(px(36.0))
                    .px(px(12.0))
                    .py(px(7.0))
                    .gap(px(10.0))
                    .text_size(px(15.0))
            })
            .part(part("label"), |s| s.text_size(px(15.0)))
            .part(part("shortcut"), |s| s.text_size(px(13.0)))
            .part(part("icon"), |s| s.w(px(17.0)).h(px(17.0)))
            .part(part("indicator"), |s| s.w(px(15.0)).h(px(15.0)))
            .part(part("chevron"), |s| s.w(px(14.0)).h(px(14.0)))
            .part(part("section"), |s| {
                s.px(px(12.0)).pt(px(7.0)).pb(px(4.0)).text_size(px(12.0))
            }),
    })
}

fn date_picker(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .h(px(28.0))
            .px(px(8.0))
            .part(PartName("trigger".into()), |s| s.h(px(28.0)).px(px(8.0))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .h(px(40.0))
            .px(px(12.0))
            .part(PartName("trigger".into()), |s| s.h(px(40.0)).px(px(12.0))),
    })
}

fn color_picker(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .w(px(236.0))
                .p(px(10.0))
                .gap(px(10.0))
                .part(PartName("area".into()), |s| s.h(px(168.0)))
                .part(PartName("hue_track".into()), |s| s.w(px(20.0)).h(px(20.0)))
                .part(PartName("marker".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("alpha_track".into()), |s| {
                    s.h(px(14.0)).rounded(px(7.0))
                })
                .part(PartName("trigger".into()), |s| {
                    s.h(px(28.0))
                        .px(px(4.0))
                        .gap(px(6.0))
                        .rounded(px(6.0))
                        .text_size(px(12.5))
                })
                .part(PartName("swatch".into()), |s| {
                    s.w(px(18.0)).h(px(18.0)).rounded(px(4.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .w(px(344.0))
                .p(px(16.0))
                .gap(px(14.0))
                .part(PartName("area".into()), |s| s.h(px(264.0)))
                .part(PartName("hue_track".into()), |s| s.w(px(28.0)).h(px(28.0)))
                .part(PartName("marker".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("alpha_track".into()), |s| {
                    s.h(px(22.0)).rounded(px(11.0))
                })
                .part(PartName("trigger".into()), |s| {
                    s.h(px(44.0))
                        .px(px(6.0))
                        .gap(px(10.0))
                        .rounded(px(9.0))
                        .text_size(px(15.0))
                })
                .part(PartName("swatch".into()), |s| {
                    s.w(px(32.0)).h(px(32.0)).rounded(px(7.0))
                }),
        ),
    }
}

fn tabs(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(8.0))
                .part(PartName("tab".into()), |s| {
                    s.h(px(32.0)).px(px(10.0)).gap(px(6.0)).text_size(px(12.5))
                })
                .part(PartName("icon".into()), |s| s.w(px(13.0)).h(px(13.0)))
                .part(PartName("panel".into()), |s| s.p(px(12.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(16.0))
                .part(PartName("tab".into()), |s| {
                    s.h(px(44.0)).px(px(18.0)).gap(px(10.0)).text_size(px(15.5))
                })
                .part(PartName("icon".into()), |s| s.w(px(17.0)).h(px(17.0)))
                .part(PartName("panel".into()), |s| s.p(px(20.0))),
        ),
    }
}

fn drawer(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .w(px(340.0))
            .h(px(260.0))
            .p(px(16.0))
            .gap(px(12.0))
            .part(part("surface"), |s| {
                s.w(px(340.0)).h(px(260.0)).p(px(16.0)).gap(px(12.0))
            })
            .part(part("title"), |s| s.text_size(px(15.5)))
            .part(part("description"), |s| s.text_size(px(12.5))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .w(px(520.0))
            .h(px(400.0))
            .p(px(24.0))
            .gap(px(20.0))
            .part(part("surface"), |s| {
                s.w(px(520.0)).h(px(400.0)).p(px(24.0)).gap(px(20.0))
            })
            .part(part("title"), |s| s.text_size(px(19.0)))
            .part(part("description"), |s| s.text_size(px(14.5))),
    })
}

fn table(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(PartName("header".into()), |s| s.h(px(30.0)))
                .part(PartName("header_cell".into()), |s| {
                    s.px(px(8.0)).text_size(px(11.5))
                })
                .part(PartName("row".into()), |s| s.h(px(26.0)))
                .part(PartName("cell".into()), |s| {
                    s.px(px(8.0)).text_size(px(12.5))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(PartName("header".into()), |s| s.h(px(42.0)))
                .part(PartName("row".into()), |s| s.h(px(42.0)))
                .part(PartName("cell".into()), |s| {
                    s.px(px(14.0)).text_size(px(14.0))
                }),
        ),
    }
}

fn avatar(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .w(px(26.0))
                .h(px(26.0))
                .part(PartName("fallback".into()), |s| s.text_size(px(10.5)))
                .part(PartName("status".into()), |s| s.w(px(8.0)).h(px(8.0)))
                .part(PartName("overflow".into()), |s| s.text_size(px(10.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .w(px(44.0))
                .h(px(44.0))
                .part(PartName("fallback".into()), |s| s.text_size(px(16.0)))
                .part(PartName("status".into()), |s| s.w(px(12.0)).h(px(12.0)))
                .part(PartName("overflow".into()), |s| s.text_size(px(13.5))),
        ),
    }
}

fn tag(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .h(px(22.0))
                .px(px(7.0))
                .gap(px(4.0))
                .text_size(px(11.5))
                .part(PartName("label".into()), |s| s.text_size(px(11.5)))
                .part(PartName("icon".into()), |s| s.w(px(12.0)).h(px(12.0)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(14.0)).h(px(14.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .h(px(30.0))
                .px(px(11.0))
                .gap(px(6.0))
                .text_size(px(13.5))
                .part(PartName("label".into()), |s| s.text_size(px(13.5)))
                .part(PartName("icon".into()), |s| s.w(px(15.0)).h(px(15.0)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(18.0)).h(px(18.0))
                }),
        ),
    }
}

fn badge(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    let (height, pad_x, font_size) = match size {
        ControlSize::Sm => (px(16.0), px(5.0), px(10.0)),
        ControlSize::Md => (px(20.0), px(6.0), px(11.0)),
        ControlSize::Lg => (px(24.0), px(8.0), px(12.0)),
    };
    Some(
        StylePatch::default()
            .min_w(height)
            .h(height)
            .px(pad_x)
            .text_size(font_size)
            .part(PartName("label".into()), move |s| s.text_size(font_size)),
    )
}

fn tags_input(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .min_h(px(28.0))
                .px(px(7.0))
                .py(px(3.0))
                .gap(px(4.0))
                .part(PartName("tag".into()), |s| {
                    s.h(px(20.0))
                        .pl(px(6.0))
                        .pr(px(3.0))
                        .gap(px(3.0))
                        .text_size(px(11.5))
                })
                .part(PartName("tag_label".into()), |s| s.text_size(px(11.5)))
                .part(PartName("tag_remove".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("input".into()), |s| s.text_size(px(12.5)))
                .part(PartName("clear_button".into()), |s| {
                    s.w(px(18.0)).h(px(18.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .min_h(px(44.0))
                .px(px(10.0))
                .py(px(6.0))
                .gap(px(8.0))
                .part(PartName("tag".into()), |s| {
                    s.h(px(28.0))
                        .pl(px(10.0))
                        .pr(px(5.0))
                        .gap(px(5.0))
                        .text_size(px(13.5))
                })
                .part(PartName("tag_label".into()), |s| s.text_size(px(13.5)))
                .part(PartName("tag_remove".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("input".into()), |s| s.text_size(px(14.5)))
                .part(PartName("clear_button".into()), |s| {
                    s.w(px(22.0)).h(px(22.0))
                }),
        ),
    }
}

fn segmented(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .h(px(30.0))
                .p(px(3.0))
                .part(PartName("item".into()), |s| {
                    s.px(px(8.0)).gap(px(5.0)).text_size(px(12.5))
                })
                .part(PartName("icon".into()), |s| s.w(px(13.0)).h(px(13.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .h(px(46.0))
                .p(px(5.0))
                .part(PartName("item".into()), |s| {
                    s.px(px(14.0)).gap(px(8.0)).text_size(px(15.5))
                })
                .part(PartName("icon".into()), |s| s.w(px(17.0)).h(px(17.0))),
        ),
    }
}

fn dialog(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .w(px(380.0))
            .p(px(16.0))
            .gap(px(12.0))
            .part(part("surface"), |s| {
                s.w(px(380.0)).p(px(16.0)).gap(px(12.0))
            })
            .part(part("title"), |s| s.text_size(px(15.5)))
            .part(part("description"), |s| s.text_size(px(12.5))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .w(px(540.0))
            .p(px(24.0))
            .gap(px(20.0))
            .part(part("surface"), |s| {
                s.w(px(540.0)).p(px(24.0)).gap(px(20.0))
            })
            .part(part("title"), |s| s.text_size(px(19.0)))
            .part(part("description"), |s| s.text_size(px(14.5))),
    })
}

fn radio(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(6.0))
                .text_size(px(12.5))
                .part(PartName("item".into()), |s| s.gap(px(6.0)))
                .part(PartName("indicator".into()), |s| s.w(px(16.0)).h(px(16.0)))
                .part(PartName("dot".into()), |s| s.w(px(6.0)).h(px(6.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(10.0))
                .text_size(px(15.5))
                .part(PartName("item".into()), |s| s.gap(px(10.0)))
                .part(PartName("indicator".into()), |s| s.w(px(22.0)).h(px(22.0)))
                .part(PartName("dot".into()), |s| s.w(px(9.0)).h(px(9.0))),
        ),
    }
}

fn alert(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .px(px(12.0))
                .py(px(9.0))
                .gap(px(10.0))
                .part(PartName("icon".into()), |s| s.w(px(16.0)).h(px(16.0)))
                .part(PartName("title".into()), |s| s.text_size(px(13.0)))
                .part(PartName("description".into()), |s| s.text_size(px(12.0)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(20.0)).h(px(20.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .px(px(18.0))
                .py(px(15.0))
                .gap(px(14.0))
                .part(PartName("icon".into()), |s| s.w(px(20.0)).h(px(20.0)))
                .part(PartName("title".into()), |s| s.text_size(px(14.5)))
                .part(PartName("description".into()), |s| s.text_size(px(13.5)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(28.0)).h(px(28.0))
                }),
        ),
    }
}

fn pagination(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(4.0))
                .part(PartName("item".into()), |s| {
                    s.min_w(px(24.0))
                        .h(px(24.0))
                        .px(px(6.0))
                        .text_size(px(12.0))
                })
                .part(PartName("active_item".into()), |s| {
                    s.min_w(px(24.0))
                        .h(px(24.0))
                        .px(px(6.0))
                        .text_size(px(12.0))
                })
                .part(PartName("nav_button".into()), |s| {
                    s.w(px(24.0)).h(px(24.0)).text_size(px(12.0))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.min_w(px(22.0)).h(px(24.0)).text_size(px(12.0))
                })
                .part(PartName("summary".into()), |s| s.text_size(px(12.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(8.0))
                .part(PartName("item".into()), |s| {
                    s.min_w(px(36.0))
                        .h(px(36.0))
                        .px(px(10.0))
                        .text_size(px(14.0))
                })
                .part(PartName("active_item".into()), |s| {
                    s.min_w(px(36.0))
                        .h(px(36.0))
                        .px(px(10.0))
                        .text_size(px(14.0))
                })
                .part(PartName("nav_button".into()), |s| {
                    s.w(px(36.0)).h(px(36.0)).text_size(px(14.0))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.min_w(px(32.0)).h(px(36.0)).text_size(px(14.0))
                })
                .part(PartName("summary".into()), |s| s.text_size(px(13.5))),
        ),
    }
}

fn slider(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .h(px(28.0))
                .part(PartName("track".into()), |s| s.h(px(4.0)))
                .part(PartName("thumb".into()), |s| s.w(px(16.0)).h(px(16.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .h(px(44.0))
                .part(PartName("track".into()), |s| s.h(px(8.0)))
                .part(PartName("thumb".into()), |s| s.w(px(24.0)).h(px(24.0))),
        ),
    }
}

fn title_bar(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .h(px(34.0))
            .px(px(6.0))
            .gap(px(6.0))
            .part(part("title"), |s| s.text_size(px(12.0)))
            .part(part("control_button"), |s| s.w(px(24.0)).h(px(24.0)))
            .part(part("close_button"), |s| s.w(px(24.0)).h(px(24.0))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .h(px(48.0))
            .px(px(12.0))
            .gap(px(10.0))
            .part(part("title"), |s| s.text_size(px(14.0)))
            .part(part("control_button"), |s| s.w(px(32.0)).h(px(32.0)))
            .part(part("close_button"), |s| s.w(px(32.0)).h(px(32.0))),
    })
}

fn toast(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    let (width, pad) = match size {
        ControlSize::Sm => (px(300.0), px(12.0)),
        ControlSize::Md => (px(360.0), px(16.0)),
        ControlSize::Lg => (px(420.0), px(18.0)),
    };
    Some(StylePatch::default().w(width).p(pad))
}

fn disclosure(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(32.0)).px(px(10.0)).gap(px(6.0)).text_size(px(13.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("icon".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("title".into()), |s| s.text_size(px(13.0)))
                .part(PartName("content".into()), |s| {
                    s.p(px(10.0)).text_size(px(13.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(50.0)).px(px(18.0)).gap(px(10.0)).text_size(px(15.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("icon".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("title".into()), |s| s.text_size(px(15.0)))
                .part(PartName("content".into()), |s| {
                    s.p(px(16.0)).text_size(px(15.0))
                }),
        ),
    }
}

fn accordion(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(34.0)).px(px(12.0)).gap(px(8.0)).text_size(px(13.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("icon".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("title".into()), |s| s.text_size(px(13.0)))
                .part(PartName("content".into()), |s| {
                    s.px(px(12.0)).py(px(8.0)).text_size(px(13.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(52.0)).px(px(20.0)).gap(px(12.0)).text_size(px(15.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("icon".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("title".into()), |s| s.text_size(px(15.0)))
                .part(PartName("content".into()), |s| {
                    s.px(px(20.0)).py(px(14.0)).text_size(px(15.0))
                }),
        ),
    }
}

fn scroll_area(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .part(part("track"), |s| s.w(px(8.0)).p(px(1.5)).rounded(px(4.0)))
            .part(part("thumb"), |s| {
                s.w(px(3.0))
                    .min_h(px(20.0))
                    .rounded(px(3.0))
                    .hover(|h| h.w(px(5.0)))
                    .pressed(|p| p.w(px(5.0)))
            }),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .part(part("track"), |s| s.w(px(12.0)).p(px(2.0)).rounded(px(6.0)))
            .part(part("thumb"), |s| {
                s.w(px(5.0))
                    .min_h(px(28.0))
                    .rounded(px(5.0))
                    .hover(|h| h.w(px(8.0)))
                    .pressed(|p| p.w(px(8.0)))
            }),
    })
}

fn popover(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .min_w(px(200.0))
            .p(px(10.0))
            .gap(px(8.0))
            .part(part("popup"), |s| {
                s.min_w(px(200.0)).p(px(10.0)).gap(px(8.0))
            })
            .part(part("title"), |s| s.text_size(px(13.5)))
            .part(part("description"), |s| s.text_size(px(11.5))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .min_w(px(280.0))
            .p(px(18.0))
            .gap(px(12.0))
            .part(part("popup"), |s| {
                s.min_w(px(280.0)).p(px(18.0)).gap(px(12.0))
            })
            .part(part("title"), |s| s.text_size(px(15.5)))
            .part(part("description"), |s| s.text_size(px(13.5))),
    })
}

fn tree_view(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Md => None,
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(PartName("row".into()), |s| {
                    s.min_h(px(24.0))
                        .px(px(6.0))
                        .gap(px(5.0))
                        .text_size(px(12.5))
                })
                .part(PartName("label".into()), |s| s.text_size(px(12.5))),
        ),
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(PartName("row".into()), |s| {
                    s.min_h(px(34.0))
                        .px(px(10.0))
                        .gap(px(8.0))
                        .text_size(px(14.0))
                })
                .part(PartName("label".into()), |s| s.text_size(px(14.0))),
        ),
    }
}

fn empty_state(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .px(px(18.0))
                .py(px(20.0))
                .gap(px(10.0))
                .part(PartName("icon".into()), |s| {
                    s.w(px(36.0)).h(px(36.0)).rounded(px(18.0))
                })
                .part(PartName("title".into()), |s| s.text_size(px(14.0)))
                .part(PartName("description".into()), |s| s.text_size(px(12.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .px(px(36.0))
                .py(px(42.0))
                .gap(px(16.0))
                .part(PartName("icon".into()), |s| {
                    s.w(px(58.0)).h(px(58.0)).rounded(px(29.0))
                })
                .part(PartName("title".into()), |s| s.text_size(px(16.5)))
                .part(PartName("description".into()), |s| s.text_size(px(13.5))),
        ),
    }
}

fn skeleton(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(6.0))
                .part(PartName("line".into()), |s| s.h(px(10.0)).rounded(px(5.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(10.0))
                .part(PartName("line".into()), |s| s.h(px(16.0)).rounded(px(7.0))),
        ),
    }
}

fn switch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .w(px(36.0))
                .h(px(20.0))
                .gap(px(6.0))
                .text_size(px(12.5))
                .part(PartName("thumb".into()), |s| s.text_size(px(9.5)))
                .part(PartName("label".into()), |s| s.text_size(px(12.5))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .w(px(52.0))
                .h(px(28.0))
                .gap(px(10.0))
                .text_size(px(15.5))
                .part(PartName("thumb".into()), |s| s.text_size(px(12.5)))
                .part(PartName("label".into()), |s| s.text_size(px(15.5))),
        ),
    }
}

fn tab_strip(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .h(px(30.0))
            .part(part("tab"), |s| {
                s.h(px(26.0)).px(px(8.0)).gap(px(6.0)).rounded(px(6.0))
            })
            .part(part("tab_label"), |s| s.text_size(px(12.0)))
            .part(part("close_button"), |s| s.w(px(16.0)).h(px(16.0)))
            .part(part("add_button"), |s| s.w(px(22.0)).h(px(22.0))),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .h(px(44.0))
            .part(part("tab"), |s| {
                s.h(px(36.0)).px(px(12.0)).gap(px(8.0)).rounded(px(11.0))
            })
            .part(part("tab_label"), |s| s.text_size(px(14.0)))
            .part(part("close_button"), |s| s.w(px(20.0)).h(px(20.0)))
            .part(part("add_button"), |s| s.w(px(30.0)).h(px(30.0))),
    })
}

fn number_input(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .h(px(28.0))
                .text_size(px(12.5))
                .part(PartName("input".into()), |s| {
                    s.px(px(8.0)).text_size(px(12.5))
                })
                .part(PartName("prefix".into()), |s| {
                    s.px(px(6.0)).text_size(px(11.5))
                })
                .part(PartName("suffix".into()), |s| {
                    s.pr(px(6.0)).text_size(px(11.5))
                })
                .part(PartName("stepper".into()), |s| s.w(px(22.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .h(px(40.0))
                .text_size(px(15.0))
                .part(PartName("input".into()), |s| {
                    s.px(px(12.0)).text_size(px(15.0))
                })
                .part(PartName("prefix".into()), |s| {
                    s.px(px(10.0)).text_size(px(13.5))
                })
                .part(PartName("suffix".into()), |s| {
                    s.pr(px(10.0)).text_size(px(13.5))
                })
                .part(PartName("stepper".into()), |s| s.w(px(28.0))),
        ),
    }
}

fn checkbox(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(6.0))
                .text_size(px(12.5))
                .part(PartName("indicator".into()), |s| {
                    s.w(px(16.0)).h(px(16.0)).rounded(px(4.5))
                })
                .part(PartName("mark".into()), |s| s.w(px(10.0)).h(px(10.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(10.0))
                .text_size(px(15.5))
                .part(PartName("indicator".into()), |s| {
                    s.w(px(22.0)).h(px(22.0)).rounded(px(6.0))
                })
                .part(PartName("mark".into()), |s| s.w(px(14.0)).h(px(14.0))),
        ),
    }
}
