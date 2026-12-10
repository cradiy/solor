//! Default neutral component styling recipes.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use solor::{Rgba, px};

use crate::style::{
    ComponentStyles, PartName, Recipe, State, StylePatch, StyleShadow, StyleValue, Token,
    WidgetStyled,
};

fn shadow_token() -> Token<Rgba> {
    Token::new("shadow")
}

fn shadow_control() -> Rc<[StyleShadow]> {
    Rc::from([StyleShadow::new(px(0.0), px(1.0), shadow_token().opacity(0.55)).blur(px(2.0))])
}

fn shadow_handle() -> Rc<[StyleShadow]> {
    Rc::from([
        StyleShadow::new(px(0.0), px(1.0), shadow_token().opacity(0.85)).blur(px(3.0)),
        StyleShadow::new(px(0.0), px(0.5), shadow_token().opacity(0.45)).blur(px(1.0)),
    ])
}

fn shadow_tooltip() -> Rc<[StyleShadow]> {
    Rc::from([
        StyleShadow::new(px(0.0), px(4.0), shadow_token().opacity(0.70)).blur(px(12.0)),
        StyleShadow::new(px(0.0), px(1.0), shadow_token().opacity(0.40)).blur(px(3.0)),
    ])
}

fn shadow_popover() -> Rc<[StyleShadow]> {
    Rc::from([
        StyleShadow::new(px(0.0), px(8.0), shadow_token().opacity(0.95)).blur(px(22.0)),
        StyleShadow::new(px(0.0), px(2.0), shadow_token().opacity(0.50)).blur(px(6.0)),
    ])
}

fn shadow_drawer() -> Rc<[StyleShadow]> {
    Rc::from([
        StyleShadow::new(px(0.0), px(6.0), shadow_token().opacity(1.0)).blur(px(18.0)),
        StyleShadow::new(px(0.0), px(2.0), shadow_token().opacity(0.45)).blur(px(6.0)),
    ])
}

fn shadow_modal() -> Rc<[StyleShadow]> {
    Rc::from([
        StyleShadow::new(px(0.0), px(16.0), shadow_token().opacity(1.0)).blur(px(36.0)),
        StyleShadow::new(px(0.0), px(4.0), shadow_token().opacity(0.60)).blur(px(12.0)),
    ])
}

/// Builds the default [`ComponentStyles`] registry containing neutral recipes for
/// `"button"`, `"input"`, `"textarea"`, `"checkbox"`, `"switch"`, `"radio"`,
/// `"slider"`, `"progress"`, `"segmented"`, `"tabs"`, `"select"`, `"menu"`, `"dialog"`,
/// `"popover"`, `"scroll_area"`, `"title_bar"`, `"tab_strip"`, `"split_pane"`,
/// `"disclosure"`, `"accordion"`, `"drawer"`, `"badge"`, `"toast"`, `"tooltip"`,
/// `"command_palette"`, `"combobox"`, `"tree_view"`, `"divider"`, `"tag"`,
/// `"breadcrumb"`, `"number_input"`, `"table"`, `"pagination"`, `"alert"`,
/// `"empty_state"`, `"skeleton"`, `"avatar"`, `"color_picker"`, `"zoom_view"`,
/// `"reorderable_list"`, `"calendar"`, `"date_picker"`, `"year_calendar"`, and
/// `"tags_input"`.
///
/// All recipes default to [`crate::style::MaterialMode::Plain`] using neutral
/// semantic tokens. `"button"` provides `"secondary"`, `"primary"`, `"dashed"`,
/// `"text"`, `"link"`, and `"destructive"` variants; `"progress"` provides
/// `"success"`, `"warning"`, and `"error"` variants; `"badge"` provides
/// `"success"`, `"warning"`, `"error"`, `"info"`, `"accent"`, and `"neutral"`
/// variants; `"toast"` provides `"info"`, `"success"`, `"warning"`, `"error"`,
/// and `"loading"` variants; form controls provide `"invalid"` validation
/// variants and customizable sub-parts.
pub fn default_styles() -> ComponentStyles {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .h(length("control_height"))
        .text_size(length("font_body"))
        .font_weight(500)
        .px(length("spacing_inline"))
        .gap(length("spacing_compact"))
        .rounded(length("radius_control"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .bg(color("surface"))
        .shadow(shadow_control())
        .hover(|s| s.bg(color("fill_hover")).border_color(color("edge_strong")))
        .pressed(|s| {
            s.bg(color("fill_pressed"))
                .border_color(color("edge_strong"))
                .scale(0.985)
        })
        .selected_style(|s| {
            s.bg(color("selection"))
                .border_color(color("selection_edge"))
                .text_color(color("on_selection"))
        })
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .disabled_style(|s| s.opacity(0.45).clear_shadow());

    let mut variants = BTreeMap::from([
        ("secondary".into(), StylePatch::default()),
        (
            "primary".into(),
            StylePatch::default()
                .bg(color("primary"))
                .text_color(color("on_primary"))
                .border_color(transparent)
                .hover(|s| {
                    s.bg(color("primary_hover"))
                        .border_color(transparent)
                        .text_color(color("on_primary"))
                })
                .pressed(|s| {
                    s.bg(color("primary_pressed"))
                        .border_color(transparent)
                        .text_color(color("on_primary"))
                })
                .selected_style(|s| {
                    s.bg(color("primary_pressed"))
                        .border_color(transparent)
                        .text_color(color("on_primary"))
                }),
        ),
        (
            "dashed".into(),
            StylePatch::default()
                .border_dashed()
                .hover(|s| {
                    s.border_color(color("primary_hover"))
                        .text_color(color("primary_hover"))
                })
                .pressed(|s| {
                    s.border_color(color("primary_pressed"))
                        .text_color(color("primary_pressed"))
                }),
        ),
        (
            "text".into(),
            StylePatch::default()
                .clear_bg()
                .clear_shadow()
                .border_color(transparent)
                .text_color(color("foreground"))
                .hover(|s| {
                    s.bg(color("foreground").opacity(0.06))
                        .border_color(transparent)
                })
                .pressed(|s| {
                    s.bg(color("foreground").opacity(0.11))
                        .border_color(transparent)
                })
                .selected_style(|s| {
                    s.bg(color("selection"))
                        .border_color(transparent)
                        .text_color(color("on_selection"))
                }),
        ),
        (
            "link".into(),
            StylePatch::default()
                .clear_bg()
                .clear_shadow()
                .border_color(transparent)
                .text_color(color("link"))
                .hover(|s| {
                    s.clear_bg()
                        .border_color(transparent)
                        .text_color(color("link_hover"))
                })
                .pressed(|s| {
                    s.clear_bg()
                        .border_color(transparent)
                        .text_color(color("link_pressed"))
                }),
        ),
        (
            "destructive".into(),
            StylePatch::default()
                .bg(color("error"))
                .text_color(color("on_error"))
                .border_color(transparent)
                .hover(|s| {
                    s.bg(color("error_hover"))
                        .border_color(transparent)
                        .text_color(color("on_error"))
                })
                .pressed(|s| {
                    s.bg(color("error_pressed"))
                        .border_color(transparent)
                        .text_color(color("on_error"))
                }),
        ),
    ]);

    for variant in variants.values_mut() {
        *variant = std::mem::take(variant).focus_visible(|s| s.focus_ring_color(color("focus")));
    }

    let button = Recipe {
        parts: BTreeSet::from(["label".into(), "icon".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    };

    let mut styles = ComponentStyles::new();
    styles.insert("button", button);
    styles.insert("input", input_recipe(false));
    styles.insert("textarea", input_recipe(true));
    styles.insert("checkbox", checkbox_recipe());
    styles.insert("switch", switch_recipe());
    styles.insert("radio", radio_recipe());
    styles.insert("slider", slider_recipe());
    styles.insert("progress", progress_recipe());
    styles.insert("progress_ring", progress_recipe());
    styles.insert("segmented", segmented_recipe());
    styles.insert("tabs", tabs_recipe());
    styles.insert("select", select_recipe());
    styles.insert("menu", menu_recipe());
    styles.insert("dialog", dialog_recipe());
    styles.insert("popover", popover_recipe());
    styles.insert("scroll_area", scroll_area_recipe());
    styles.insert("title_bar", title_bar_recipe());
    styles.insert("tab_strip", tab_strip_recipe());
    styles.insert("split_pane", split_pane_recipe());
    styles.insert("disclosure", disclosure_recipe());
    styles.insert("accordion", accordion_recipe());
    styles.insert("drawer", drawer_recipe());
    styles.insert("badge", badge_recipe());
    styles.insert("toast", toast_recipe());
    styles.insert("tooltip", tooltip_recipe());
    styles.insert("command_palette", command_palette_recipe());
    styles.insert("combobox", combobox_recipe());
    styles.insert("tree_view", tree_view_recipe());
    styles.insert("divider", divider_recipe());
    styles.insert("tag", tag_recipe());
    styles.insert("breadcrumb", breadcrumb_recipe());
    styles.insert("number_input", number_input_recipe());
    styles.insert("table", table_recipe());
    styles.insert("pagination", pagination_recipe());
    styles.insert("alert", alert_recipe());
    styles.insert("empty_state", empty_state_recipe());
    styles.insert("skeleton", skeleton_recipe());
    styles.insert("avatar", avatar_recipe());
    styles.insert("color_picker", color_picker_recipe());
    styles.insert("zoom_view", zoom_view_recipe());
    styles.insert("reorderable_list", reorderable_list_recipe());
    styles.insert("calendar", calendar_recipe());
    styles.insert("date_picker", date_picker_recipe());
    styles.insert("year_calendar", year_calendar_recipe());
    styles.insert("tags_input", tags_input_recipe());
    styles.insert("navigation_rail", navigation_rail_recipe());
    styles.insert("floating_toolbar", floating_toolbar_recipe());
    styles.insert("fab_menu", fab_menu_recipe());
    styles.insert("loading_indicator", loading_indicator_recipe());
    styles.insert("card", card_recipe());
    styles.insert("list_item", list_item_recipe());
    styles.insert("navigation_bar", navigation_bar_recipe());
    styles.insert("app_bar", app_bar_recipe());
    styles.insert("search_bar", search_bar_recipe());
    styles.insert("bottom_sheet", bottom_sheet_recipe());
    super::default_sizes::insert_sizes(&mut styles);
    styles
}

fn input_recipe(multiline: bool) -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .text_size(length("font_body"))
        .font_weight(400)
        .rounded(length("radius_control"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .bg(color("surface"))
        .gap(length("spacing_compact"))
        .hover(|s| s.border_color(color("edge_strong")))
        .focus_visible(|s| {
            s.border_color(color("primary"))
                .focus_ring_color(color("focus"))
        })
        .disabled_style(|s| {
            s.bg(color("surface_disabled"))
                .text_color(color("foreground_disabled"))
                .border_color(color("edge_subtle"))
                .opacity(0.65)
        })
        .part(PartName("placeholder".into()), |s| {
            s.text_color(color("placeholder"))
        })
        .part(PartName("caret".into()), |s| {
            s.text_color(color("primary")).w(px(1.5))
        })
        .part(PartName("selection".into()), |s| s.bg(color("selection")))
        .part(PartName("action_button".into()), |s| {
            s.text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
        });

    let base = if multiline {
        base.w(px(320.0))
            .min_w(px(120.0))
            .px(px(12.0))
            .py(px(8.0))
            .part(PartName("resize_handle".into()), |s| {
                s.text_color(color("foreground_muted").opacity(0.75))
                    .hover(|h| h.text_color(color("primary")))
            })
            .part(PartName("scrollbar".into()), |s| {
                s.text_color(color("foreground_muted").opacity(0.45))
                    .hover(|h| {
                        h.text_color(color("foreground_muted").opacity(0.75))
                            .bg(color("fill_hover").opacity(0.5))
                    })
                    .pressed(|p| p.text_color(color("primary").opacity(0.85)))
            })
    } else {
        base.w(px(240.0))
            .min_w(px(120.0))
            .h(length("control_height"))
            .px(px(12.0))
    };

    let variants = BTreeMap::from([
        (
            "invalid".into(),
            StylePatch::default()
                .border_color(color("error"))
                .hover(|s| s.border_color(color("error_hover")))
                .focus_visible(|s| {
                    s.border_color(color("error"))
                        .focus_ring_color(color("error").opacity(0.35))
                }),
        ),
        ("outlined".into(), StylePatch::default()),
        (
            "filled".into(),
            StylePatch::default().bg(color("muted_surface")),
        ),
    ]);

    let mut parts = BTreeSet::from([
        "placeholder".into(),
        "caret".into(),
        "selection".into(),
        "action_button".into(),
    ]);
    if multiline {
        parts.insert("resize_handle".into());
        parts.insert("scrollbar".into());
    }

    Recipe {
        parts,
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn invalid_indicator_variant() -> StylePatch {
    let color = |name| Token::<Rgba>::new(name);
    StylePatch::default().part(PartName("indicator".into()), |s| {
        s.border_color(color("error"))
            .hover(|h| h.border_color(color("error_hover")))
            .focus_visible(|f| f.focus_ring_color(color("error").opacity(0.35)))
    })
}

fn checkbox_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .gap(length("spacing_compact"))
        .py(px(2.0))
        .text_size(length("font_body"))
        .font_weight(400)
        .text_color(color("foreground"))
        .disabled_style(|s| s.text_color(color("foreground_disabled")).opacity(0.6))
        .part(PartName("indicator".into()), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .rounded(px(5.0))
                .bg(color("surface"))
                .border(px(1.5))
                .border_solid()
                .border_color(color("edge_strong"))
                .selected_style(|st| st.bg(color("primary")).border_color(color("primary")))
                .indeterminate_style(|st| st.bg(color("primary")).border_color(color("primary")))
                .hover(|h| h.border_color(color("primary_hover")))
                .state(State::Selected & State::Hovered, |st| {
                    st.bg(color("primary_hover"))
                        .border_color(color("primary_hover"))
                })
                .state(State::Indeterminate & State::Hovered, |st| {
                    st.bg(color("primary_hover"))
                        .border_color(color("primary_hover"))
                })
                .pressed(|p| p.border_color(color("primary_pressed")))
                .state(State::Selected & State::Pressed, |st| {
                    st.bg(color("primary_pressed"))
                        .border_color(color("primary_pressed"))
                })
                .state(State::Indeterminate & State::Pressed, |st| {
                    st.bg(color("primary_pressed"))
                        .border_color(color("primary_pressed"))
                })
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.bg(color("surface_disabled")).border_color(color("edge")))
                .state(State::Selected & State::Disabled, |st| {
                    st.bg(color("fill_disabled"))
                        .border_color(color("fill_disabled"))
                })
                .state(State::Indeterminate & State::Disabled, |st| {
                    st.bg(color("fill_disabled"))
                        .border_color(color("fill_disabled"))
                })
        })
        .part(PartName("mark".into()), |s| {
            s.w(px(12.0))
                .h(px(12.0))
                .text_color(color("on_primary"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        });

    Recipe {
        parts: BTreeSet::from(["indicator".into(), "mark".into(), "label".into()]),
        base,
        variants: BTreeMap::from([("invalid".into(), invalid_indicator_variant())]),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn switch_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(44.0))
        .h(px(24.0))
        .p(px(2.0))
        .rounded(px(999.0))
        .bg(color("edge"))
        .border(px(1.0))
        .border_solid()
        .border_color(transparent)
        .gap(length("spacing_compact"))
        .text_size(length("font_body"))
        .font_weight(400)
        .text_color(color("foreground"))
        .hover(|h| h.bg(color("edge_strong")))
        .selected_style(|s| s.bg(color("primary")))
        .state(State::Selected & State::Hovered, |s| {
            s.bg(color("primary_hover"))
        })
        .state(State::Selected & State::Pressed, |s| {
            s.bg(color("primary_pressed"))
        })
        .focus_visible(|f| f.focus_ring_color(color("focus")))
        .disabled_style(|d| d.opacity(0.45))
        .part(PartName("thumb".into()), |s| {
            s.bg(color("surface_contrast"))
                .text_color(color("foreground_secondary"))
                .text_size(px(11.0))
                .font_weight(600)
                .shadow(shadow_handle())
                .selected_style(|st| st.text_color(color("primary")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).clear_shadow())
        })
        .part(PartName("label".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(length("font_body"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        });

    let variants = BTreeMap::from([(
        "invalid".into(),
        StylePatch::default()
            .border_color(color("error"))
            .focus_visible(|f| f.focus_ring_color(color("error").opacity(0.35))),
    )]);

    Recipe {
        parts: BTreeSet::from(["thumb".into(), "label".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn radio_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .gap(length("spacing_compact"))
        .text_size(length("font_body"))
        .font_weight(400)
        .text_color(color("foreground"))
        .part(PartName("item".into()), |s| {
            s.gap(length("spacing_compact"))
                .py(px(2.0))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.6))
        })
        .part(PartName("indicator".into()), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .rounded(px(999.0))
                .bg(color("surface"))
                .border(px(1.5))
                .border_solid()
                .border_color(color("edge_strong"))
                .selected_style(|st| st.bg(color("primary")).border_color(color("primary")))
                .hover(|h| h.border_color(color("primary_hover")))
                .state(State::Selected & State::Hovered, |st| {
                    st.bg(color("primary_hover"))
                        .border_color(color("primary_hover"))
                })
                .pressed(|p| p.border_color(color("primary_pressed")))
                .state(State::Selected & State::Pressed, |st| {
                    st.bg(color("primary_pressed"))
                        .border_color(color("primary_pressed"))
                })
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.bg(color("surface_disabled")).border_color(color("edge")))
                .state(State::Selected & State::Disabled, |st| {
                    st.bg(color("fill_disabled"))
                        .border_color(color("fill_disabled"))
                })
        })
        .part(PartName("dot".into()), |s| {
            s.w(px(7.0))
                .h(px(7.0))
                .rounded(px(999.0))
                .bg(color("on_primary"))
                .disabled_style(|d| d.bg(color("foreground_disabled")))
        });

    Recipe {
        parts: BTreeSet::from([
            "item".into(),
            "indicator".into(),
            "dot".into(),
            "label".into(),
        ]),
        base,
        variants: BTreeMap::from([("invalid".into(), invalid_indicator_variant())]),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn slider_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .w(px(280.0))
        .h(px(36.0))
        .focus_visible(|f| f.focus_ring_color(color("focus")))
        .disabled_style(|d| d.opacity(0.55))
        .part(PartName("track".into()), |s| {
            s.h(px(6.0))
                .rounded(px(999.0))
                .bg(color("edge"))
                .disabled_style(|d| d.bg(color("surface_disabled")))
        })
        .part(PartName("fill".into()), |s| {
            s.bg(color("primary"))
                .disabled_style(|d| d.bg(color("fill_disabled")))
        })
        .part(PartName("thumb".into()), |s| {
            s.w(px(20.0))
                .h(px(20.0))
                .rounded(px(999.0))
                .bg(color("surface_contrast"))
                .border(px(2.0))
                .border_solid()
                .border_color(color("primary"))
                .shadow(shadow_handle())
                .hover(|h| h.border_color(color("primary_hover")))
                .pressed(|p| p.border_color(color("primary_pressed")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| {
                    d.bg(color("surface_disabled"))
                        .border_color(color("fill_disabled"))
                        .clear_shadow()
                })
        });

    let invalid = StylePatch::default()
        .focus_visible(|f| f.focus_ring_color(color("error").opacity(0.35)))
        .part(PartName("fill".into()), |s| s.bg(color("error")))
        .part(PartName("thumb".into()), |s| {
            s.border_color(color("error"))
                .hover(|h| h.border_color(color("error_hover")))
                .focus_visible(|f| f.focus_ring_color(color("error").opacity(0.35)))
        });

    Recipe {
        parts: BTreeSet::from(["track".into(), "fill".into(), "thumb".into()]),
        base,
        variants: BTreeMap::from([("invalid".into(), invalid)]),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn progress_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .gap(px(10.0))
        .text_color(color("foreground"))
        .text_size(px(12.5))
        .font_weight(500)
        .part(PartName("track".into()), |s| {
            s.h(px(6.0)).rounded(px(999.0)).bg(color("fill_hover"))
        })
        .part(PartName("fill".into()), |s| s.bg(color("primary")))
        .part(PartName("label".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .text_size(px(12.5))
                .font_weight(500)
        });

    let mut variants = BTreeMap::new();
    for name in ["success", "warning", "error"] {
        variants.insert(
            name.into(),
            StylePatch::default().part(PartName("fill".into()), |s| s.bg(color(name))),
        );
    }

    Recipe {
        parts: BTreeSet::from(["track".into(), "fill".into(), "label".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn segmented_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .w(px(300.0))
        .h(px(38.0))
        .p(px(4.0))
        .rounded(px(999.0))
        .bg(StyleValue::from(color("muted_surface")).mix(color("surface_sunken"), 0.35))
        .disabled_style(|d| d.opacity(0.5))
        .part(PartName("item".into()), |s| {
            s.px(px(10.0))
                .gap(px(6.0))
                .rounded(px(999.0))
                .text_size(length("font_body"))
                .font_weight(500)
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
                .selected_style(|st| st.text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("indicator".into()), |s| {
            s.rounded(px(999.0))
                .bg(color("surface_raised"))
                .shadow(shadow_handle())
                .disabled_style(|d| d.bg(color("surface_disabled")).clear_shadow())
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
                .selected_style(|st| st.text_color(color("foreground")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        });

    Recipe {
        parts: BTreeSet::from(["item".into(), "indicator".into(), "icon".into()]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn tabs_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .gap(px(12.0))
        .text_size(length("font_body"))
        .text_color(color("foreground"))
        .part(PartName("list".into()), |s| {
            s.gap(px(4.0)).border_color(color("divider"))
        })
        .part(PartName("tab".into()), |s| {
            s.h(px(38.0))
                .px(px(14.0))
                .gap(px(8.0))
                .rounded(px(8.0))
                .text_size(length("font_body"))
                .font_weight(500)
                .text_color(color("foreground_secondary"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")))
                .selected_style(|st| st.text_color(color("primary")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("indicator".into()), |s| {
            s.h(px(2.5))
                .rounded(px(999.0))
                .bg(color("primary"))
                .disabled_style(|d| d.bg(color("fill_disabled")))
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .text_color(color("foreground_secondary"))
                .hover(|h| h.text_color(color("foreground")))
                .selected_style(|st| st.text_color(color("primary")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("panel".into()), |s| {
            s.p(px(16.0))
                .rounded(length("radius_control"))
                .bg(color("surface"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .text_color(color("foreground"))
                .text_size(length("font_body"))
        });

    Recipe {
        parts: BTreeSet::from([
            "list".into(),
            "tab".into(),
            "indicator".into(),
            "icon".into(),
            "panel".into(),
        ]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn select_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(240.0))
        .min_w(px(120.0))
        .h(length("control_height"))
        .px(px(12.0))
        .gap(length("spacing_compact"))
        .rounded(length("radius_control"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .bg(color("surface"))
        .text_size(length("font_body"))
        .font_weight(400)
        .text_color(color("foreground"))
        .hover(|s| s.border_color(color("edge_strong")))
        .selected_style(|s| s.border_color(color("primary")))
        .focus_visible(|s| {
            s.border_color(color("primary"))
                .focus_ring_color(color("focus"))
        })
        .disabled_style(|s| {
            s.bg(color("surface_disabled"))
                .text_color(color("foreground_disabled"))
                .border_color(color("edge_subtle"))
                .opacity(0.65)
        })
        .part(PartName("value".into()), |s| {
            s.text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("placeholder".into()), |s| {
            s.text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("placeholder"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("chevron".into()), |s| {
            s.w(px(14.0))
                .h(px(14.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("popup".into()), |s| {
            s.p(px(4.0))
                .gap(px(2.0))
                .rounded(length("radius_control"))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_popover())
        })
        .part(PartName("option".into()), |s| {
            s.min_h(px(32.0))
                .px(px(10.0))
                .py(px(6.0))
                .gap(px(8.0))
                .rounded(px(6.0))
                .text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|st| {
                    st.bg(color("selection"))
                        .text_color(color("on_selection"))
                        .font_weight(500)
                })
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.55))
        })
        .part(PartName("option_description".into()), |s| {
            s.text_size(px(12.0))
                .font_weight(400)
                .text_color(color("foreground_muted"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("check".into()), |s| {
            s.w(px(14.0))
                .h(px(14.0))
                .text_color(color("on_selection"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .text_color(color("foreground_secondary"))
                .selected_style(|st| st.text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("empty".into()), |s| {
            s.px(px(10.0))
                .py(px(12.0))
                .text_size(px(13.0))
                .text_color(color("foreground_muted"))
        });

    let variants = BTreeMap::from([
        ("outline".into(), StylePatch::default()),
        (
            "filled".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
                .hover(|s| s.bg(color("fill_hover")).border_color(color("edge_strong")))
                .selected_style(|s| s.bg(color("surface")).border_color(color("primary"))),
        ),
        (
            "subtle".into(),
            StylePatch::default()
                .bg(transparent)
                .border_color(transparent)
                .hover(|s| s.bg(color("fill_hover")).border_color(transparent))
                .selected_style(|s| s.bg(color("fill_hover")).border_color(color("edge"))),
        ),
        (
            "invalid".into(),
            StylePatch::default()
                .border_color(color("error"))
                .hover(|s| s.border_color(color("error_hover")))
                .selected_style(|s| s.border_color(color("error")))
                .focus_visible(|s| {
                    s.border_color(color("error"))
                        .focus_ring_color(color("error").opacity(0.35))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "value".into(),
            "placeholder".into(),
            "chevron".into(),
            "popup".into(),
            "option".into(),
            "option_description".into(),
            "check".into(),
            "icon".into(),
            "empty".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn menu_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .min_w(px(184.0))
        .p(px(4.0))
        .gap(px(2.0))
        .rounded(length("radius_control"))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .shadow(shadow_popover())
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .part(PartName("popup".into()), |s| {
            s.min_w(px(184.0))
                .p(px(4.0))
                .gap(px(2.0))
                .rounded(length("radius_control"))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_popover())
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("item".into()), |s| {
            s.min_h(px(30.0))
                .px(px(10.0))
                .py(px(5.0))
                .gap(px(8.0))
                .rounded(px(6.0))
                .text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|st| st.bg(color("fill_hover")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.55))
        })
        .part(PartName("destructive_item".into()), |s| {
            s.text_color(color("error"))
                .hover(|h| {
                    h.bg(color("error").opacity(0.10))
                        .text_color(color("error"))
                })
                .selected_style(|st| {
                    st.bg(color("error").opacity(0.10))
                        .text_color(color("error"))
                })
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.55))
        })
        .part(PartName("label".into()), |s| {
            s.text_size(length("font_body")).font_weight(400)
        })
        .part(PartName("shortcut".into()), |s| {
            s.text_size(px(12.0))
                .font_weight(400)
                .text_color(color("foreground_muted"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .text_color(color("foreground_secondary"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("indicator".into()), |s| {
            s.w(px(14.0))
                .h(px(14.0))
                .text_color(color("primary"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("chevron".into()), |s| {
            s.w(px(13.0))
                .h(px(13.0))
                .text_color(color("foreground_muted"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("separator".into()), |s| {
            s.h(px(1.0))
                .py(px(4.0))
                .px(px(6.0))
                .bg(color("edge_subtle"))
        })
        .part(PartName("section".into()), |s| {
            s.px(px(10.0))
                .pt(px(6.0))
                .pb(px(3.0))
                .text_size(px(11.0))
                .font_weight(600)
                .text_color(color("foreground_muted"))
        });

    let compact = StylePatch::default()
        .p(px(3.0))
        .part(PartName("popup".into()), |s| s.p(px(3.0)))
        .part(PartName("item".into()), |s| {
            s.min_h(px(26.0))
                .px(px(8.0))
                .py(px(3.0))
                .text_size(px(13.0))
        })
        .part(PartName("label".into()), |s| s.text_size(px(13.0)))
        .part(PartName("section".into()), |s| {
            s.px(px(8.0)).pt(px(4.0)).pb(px(2.0))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("compact".into(), compact),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "popup".into(),
            "item".into(),
            "destructive_item".into(),
            "label".into(),
            "shortcut".into(),
            "icon".into(),
            "indicator".into(),
            "chevron".into(),
            "separator".into(),
            "section".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn dialog_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .w(px(460.0))
        .min_w(px(300.0))
        .p(px(20.0))
        .gap(px(16.0))
        .rounded(px(12.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .shadow(shadow_modal())
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .part(PartName("backdrop".into()), |s| s.bg(color("scrim")))
        .part(PartName("surface".into()), |s| {
            s.w(px(460.0))
                .min_w(px(300.0))
                .p(px(20.0))
                .gap(px(16.0))
                .rounded(px(12.0))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_modal())
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("header".into()), |s| s.gap(px(4.0)))
        .part(PartName("title".into()), |s| {
            s.text_size(px(17.0))
                .font_weight(600)
                .text_color(color("foreground"))
        })
        .part(PartName("description".into()), |s| {
            s.text_size(px(13.5))
                .font_weight(400)
                .text_color(color("foreground_muted"))
        })
        .part(PartName("body".into()), |s| {
            s.py(px(6.0))
                .gap(px(12.0))
                .text_size(length("font_body"))
                .text_color(color("foreground"))
        })
        .part(PartName("footer".into()), |s| s.gap(px(8.0)))
        .part(PartName("close_button".into()), |s| {
            s.w(px(28.0))
                .h(px(28.0))
                .rounded(px(6.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        });

    let alert = StylePatch::default()
        .w(px(420.0))
        .part(PartName("surface".into()), |s| s.w(px(420.0)));
    let wide = StylePatch::default()
        .w(px(620.0))
        .part(PartName("surface".into()), |s| s.w(px(620.0)));

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("alert".into(), alert),
        ("wide".into(), wide),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "backdrop".into(),
            "surface".into(),
            "header".into(),
            "title".into(),
            "description".into(),
            "body".into(),
            "footer".into(),
            "close_button".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn popover_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .min_w(px(240.0))
        .p(px(14.0))
        .gap(px(10.0))
        .rounded(px(10.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .shadow(shadow_popover())
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .part(PartName("popup".into()), |s| {
            s.min_w(px(240.0))
                .p(px(14.0))
                .gap(px(10.0))
                .rounded(px(10.0))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_popover())
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("header".into()), |s| s.gap(px(2.0)))
        .part(PartName("title".into()), |s| {
            s.text_size(px(14.5))
                .font_weight(600)
                .text_color(color("foreground"))
        })
        .part(PartName("description".into()), |s| {
            s.text_size(px(12.5))
                .font_weight(400)
                .text_color(color("foreground_muted"))
        })
        .part(PartName("body".into()), |s| {
            s.gap(px(8.0))
                .text_size(length("font_body"))
                .text_color(color("foreground"))
        })
        .part(PartName("close_button".into()), |s| {
            s.w(px(24.0))
                .h(px(24.0))
                .rounded(px(6.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        });

    let compact = StylePatch::default()
        .min_w(px(200.0))
        .p(px(10.0))
        .gap(px(8.0))
        .part(PartName("popup".into()), |s| {
            s.min_w(px(200.0)).p(px(10.0)).gap(px(8.0))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("compact".into(), compact),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "popup".into(),
            "header".into(),
            "title".into(),
            "description".into(),
            "body".into(),
            "close_button".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn scroll_area_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .min_w(px(0.0))
        .min_h(px(0.0))
        .part(PartName("viewport".into()), |s| {
            s.min_w(px(0.0)).min_h(px(0.0))
        })
        .part(PartName("track".into()), |s| {
            s.w(px(10.0))
                .p(px(2.0))
                .rounded(px(5.0))
                .bg(transparent)
                .hover(|h| h.bg(color("fill_hover").opacity(0.55)))
        })
        .part(PartName("thumb".into()), |s| {
            s.w(px(4.0))
                .min_h(px(24.0))
                .rounded(px(4.0))
                .bg(color("foreground_muted").opacity(0.42))
                .hover(|h| h.w(px(6.0)).bg(color("foreground_muted").opacity(0.72)))
                .pressed(|p| p.w(px(6.0)).bg(color("primary").opacity(0.85)))
        })
        .part(PartName("corner".into()), |s| s.bg(transparent));

    let thin = StylePatch::default()
        .part(PartName("track".into()), |s| {
            s.w(px(8.0)).p(px(1.5)).rounded(px(4.0))
        })
        .part(PartName("thumb".into()), |s| {
            s.w(px(3.0))
                .min_h(px(20.0))
                .rounded(px(3.0))
                .hover(|h| h.w(px(5.0)))
                .pressed(|p| p.w(px(5.0)))
        });

    let classic = StylePatch::default()
        .part(PartName("track".into()), |s| {
            s.w(px(12.0))
                .p(px(2.0))
                .rounded(px(6.0))
                .bg(color("fill_hover").opacity(0.45))
                .hover(|h| h.bg(color("fill_hover").opacity(0.85)))
        })
        .part(PartName("thumb".into()), |s| {
            s.w(px(6.0))
                .min_h(px(28.0))
                .hover(|h| h.w(px(8.0)))
                .pressed(|p| p.w(px(8.0)))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("thin".into(), thin),
        ("classic".into(), classic),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "viewport".into(),
            "track".into(),
            "thumb".into(),
            "corner".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn title_bar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .h(px(40.0))
        .bg(color("surface"))
        .border(px(1.0))
        .border_color(color("edge_subtle"))
        .text_color(color("foreground"))
        .text_size(length("font_body"))
        .px(px(8.0))
        .gap(px(8.0))
        .part(PartName("leading".into()), |s| s.gap(px(6.0)).px(px(2.0)))
        .part(PartName("center".into()), |s| s.gap(px(6.0)).px(px(4.0)))
        .part(PartName("title".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(px(13.0))
                .font_weight(600)
        })
        .part(PartName("trailing".into()), |s| s.gap(px(6.0)).px(px(2.0)))
        .part(PartName("controls".into()), |s| s.gap(px(4.0)).px(px(4.0)))
        .part(PartName("control_button".into()), |s| {
            s.w(px(28.0))
                .h(px(28.0))
                .rounded(px(6.0))
                .bg(transparent)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("fill_hover")))
                .pressed(|p| p.bg(color("fill_pressed")))
        })
        .part(PartName("close_button".into()), |s| {
            s.w(px(28.0))
                .h(px(28.0))
                .rounded(px(6.0))
                .bg(transparent)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("error")).text_color(color("on_error")))
                .pressed(|p| p.bg(color("error_pressed")).text_color(color("on_error")))
        });

    let transparent_variant = StylePatch::default()
        .bg(transparent)
        .border(px(0.0))
        .border_color(transparent);

    let compact_variant = StylePatch::default()
        .h(px(34.0))
        .px(px(6.0))
        .gap(px(6.0))
        .part(PartName("title".into()), |s| s.text_size(px(12.0)))
        .part(PartName("control_button".into()), |s| {
            s.w(px(24.0)).h(px(24.0))
        })
        .part(PartName("close_button".into()), |s| {
            s.w(px(24.0)).h(px(24.0))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("transparent".into(), transparent_variant),
        ("compact".into(), compact_variant),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "leading".into(),
            "center".into(),
            "title".into(),
            "trailing".into(),
            "controls".into(),
            "control_button".into(),
            "close_button".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn tab_strip_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .h(px(38.0))
        .bg(transparent)
        .gap(px(4.0))
        .px(px(4.0))
        .part(PartName("track".into()), |s| s.gap(px(1.0)).px(px(8.0)))
        .part(PartName("tab".into()), |s| {
            s.h(px(32.0))
                .px(px(10.0))
                .gap(px(8.0))
                .rounded(px(10.0))
                .bg(transparent)
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .selected_style(|sel| sel.bg(color("surface")).text_color(color("foreground")))
                .disabled_style(|d| d.opacity(0.45))
        })
        .part(PartName("tab_icon".into()), |s| s.w(px(14.0)).h(px(14.0)))
        .part(PartName("tab_label".into()), |s| {
            s.text_size(px(13.0)).font_weight(500)
        })
        .part(PartName("close_button".into()), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .rounded(px(9.0))
                .bg(transparent)
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_pressed")).text_color(color("foreground")))
        })
        .part(PartName("divider".into()), |s| {
            s.w(px(1.0)).h(px(16.0)).bg(color("edge"))
        })
        .part(PartName("add_button".into()), |s| {
            s.w(px(26.0))
                .h(px(26.0))
                .rounded(px(13.0))
                .bg(transparent)
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")))
        })
        .part(PartName("drop_indicator".into()), |s| {
            s.bg(color("primary").opacity(0.20))
                .border(px(1.5))
                .border_dashed()
                .border_color(color("primary"))
                .rounded(px(8.0))
        })
        .part(PartName("preview_card".into()), |s| {
            s.w(px(256.0))
                .p(px(12.0))
                .gap(px(4.0))
                .rounded(px(12.0))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .text_color(color("foreground"))
                .shadow(shadow_popover())
        });

    let pill_variant = StylePatch::default()
        .h(px(36.0))
        .part(PartName("track".into()), |s| s.gap(px(4.0)).px(px(4.0)))
        .part(PartName("tab".into()), h_pill_tab);

    let compact_variant = StylePatch::default()
        .h(px(30.0))
        .part(PartName("tab".into()), |s| {
            s.h(px(26.0)).px(px(8.0)).gap(px(6.0)).rounded(px(6.0))
        })
        .part(PartName("tab_label".into()), |s| s.text_size(px(12.0)))
        .part(PartName("close_button".into()), |s| {
            s.w(px(16.0)).h(px(16.0))
        })
        .part(PartName("add_button".into()), |s| s.w(px(22.0)).h(px(22.0)));

    let variants = BTreeMap::from([
        ("chrome".into(), StylePatch::default()),
        ("default".into(), StylePatch::default()),
        ("pill".into(), pill_variant),
        ("compact".into(), compact_variant),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "track".into(),
            "tab".into(),
            "tab_icon".into(),
            "tab_label".into(),
            "close_button".into(),
            "divider".into(),
            "add_button".into(),
            "drop_indicator".into(),
            "preview_card".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn h_pill_tab(s: StylePatch) -> StylePatch {
    s.h(px(28.0)).rounded(px(8.0))
}

fn split_pane_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .bg(transparent)
        .part(PartName("first".into()), |s| s.bg(transparent))
        .part(PartName("second".into()), |s| s.bg(transparent))
        .part(PartName("handle".into()), |s| {
            s.w(px(1.0))
                .bg(color("edge"))
                .hover(|h| h.w(px(3.0)).bg(color("primary")))
                .pressed(|p| p.w(px(3.0)).bg(color("primary")))
                .focus_visible(|f| {
                    f.w(px(3.0))
                        .bg(color("focus"))
                        .focus_ring_color(color("focus"))
                })
                .disabled_style(|d| d.opacity(0.45))
        })
        .part(PartName("handle_grip".into()), |s| {
            s.w(px(4.0))
                .h(px(28.0))
                .rounded(px(2.0))
                .bg(color("edge_strong"))
                .hover(|h| h.bg(color("primary")))
                .pressed(|p| p.bg(color("primary")))
        });

    let ghost_variant = StylePatch::default().part(PartName("handle".into()), |s| {
        s.bg(transparent)
            .hover(|h| h.w(px(3.0)).bg(color("primary")))
            .pressed(|p| p.w(px(3.0)).bg(color("primary")))
    });

    let grip_variant = StylePatch::default().part(PartName("handle".into()), |s| {
        s.w(px(6.0))
            .bg(color("canvas"))
            .hover(|h| h.w(px(6.0)).bg(color("fill_hover")))
            .pressed(|p| p.w(px(6.0)).bg(color("fill_pressed")))
    });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("ghost".into(), ghost_variant),
        ("grip".into(), grip_variant),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "first".into(),
            "second".into(),
            "handle".into(),
            "handle_grip".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn disclosure_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .rounded(length("radius_control"))
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .gap(px(0.0))
        .part(PartName("trigger".into()), |s| {
            s.h(px(40.0))
                .px(px(12.0))
                .gap(px(8.0))
                .rounded(length("radius_control"))
                .bg(transparent)
                .text_color(color("foreground"))
                .text_size(length("font_body"))
                .font_weight(500)
                .hover(|h| h.bg(color("fill_hover")))
                .pressed(|p| p.bg(color("fill_pressed")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.opacity(0.45))
        })
        .part(PartName("chevron".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
                .selected_style(|sel| sel.text_color(color("foreground")))
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .text_color(color("foreground_secondary"))
        })
        .part(PartName("title".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(length("font_body"))
                .font_weight(500)
        })
        .part(PartName("content".into()), |s| {
            s.p(px(12.0))
                .bg(transparent)
                .border_color(color("divider"))
                .text_color(color("foreground_secondary"))
                .text_size(length("font_body"))
        });

    let ghost_variant = StylePatch::default()
        .bg(transparent)
        .border(px(0.0))
        .border_color(transparent)
        .rounded(length("radius_control"))
        .part(PartName("content".into()), |s| s.border_color(transparent));

    let card_variant = StylePatch::default()
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_color(color("edge"))
        .shadow(shadow_control());

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("ghost".into(), ghost_variant),
        ("card".into(), card_variant),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "trigger".into(),
            "chevron".into(),
            "icon".into(),
            "title".into(),
            "content".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn accordion_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .bg(transparent)
        .gap(px(0.0))
        .rounded(px(0.0))
        .border(px(0.0))
        .border_color(transparent)
        .part(PartName("item".into()), |s| {
            s.bg(transparent)
                .border(px(0.0))
                .border_color(color("divider"))
                .rounded(px(0.0))
        })
        .part(PartName("trigger".into()), |s| {
            s.h(px(44.0))
                .px(px(16.0))
                .gap(px(10.0))
                .rounded(px(0.0))
                .bg(transparent)
                .text_color(color("foreground"))
                .text_size(length("font_body"))
                .font_weight(500)
                .hover(|h| h.bg(color("fill_hover")))
                .pressed(|p| p.bg(color("fill_pressed")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.opacity(0.45))
        })
        .part(PartName("chevron".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
                .selected_style(|sel| sel.text_color(color("foreground")))
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .text_color(color("foreground_secondary"))
        })
        .part(PartName("title".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(length("font_body"))
                .font_weight(500)
        })
        .part(PartName("content".into()), |s| {
            s.px(px(16.0))
                .py(px(12.0))
                .bg(transparent)
                .text_color(color("foreground_secondary"))
                .text_size(length("font_body"))
        });

    let bordered_variant = StylePatch::default()
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .rounded(length("radius_control"))
        .gap(px(0.0));

    let card_variant = StylePatch::default()
        .bg(transparent)
        .border(px(0.0))
        .gap(px(8.0))
        .part(PartName("item".into()), |s| {
            s.bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .rounded(length("radius_control"))
                .shadow(shadow_control())
        })
        .part(PartName("trigger".into()), |s| {
            s.rounded(length("radius_control"))
        });

    let ghost_variant = StylePatch::default()
        .bg(transparent)
        .border(px(0.0))
        .gap(px(2.0))
        .part(PartName("item".into()), |s| {
            s.bg(transparent)
                .border(px(0.0))
                .border_color(transparent)
                .rounded(length("radius_control"))
        })
        .part(PartName("trigger".into()), |s| {
            s.rounded(length("radius_control"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("bordered".into(), bordered_variant),
        ("card".into(), card_variant),
        ("ghost".into(), ghost_variant),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "item".into(),
            "trigger".into(),
            "chevron".into(),
            "icon".into(),
            "title".into(),
            "content".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn drawer_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(420.0))
        .h(px(320.0))
        .p(px(20.0))
        .gap(px(16.0))
        .rounded(px(0.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .shadow(shadow_drawer())
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .part(PartName("backdrop".into()), |s| {
            s.bg(color("scrim")).p(px(0.0))
        })
        .part(PartName("surface".into()), |s| {
            s.w(px(420.0))
                .h(px(320.0))
                .p(px(20.0))
                .gap(px(16.0))
                .rounded(px(0.0))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_drawer())
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("header".into()), |s| s.gap(px(4.0)))
        .part(PartName("title".into()), |s| {
            s.text_size(px(17.0))
                .font_weight(600)
                .text_color(color("foreground"))
        })
        .part(PartName("description".into()), |s| {
            s.text_size(px(13.5))
                .font_weight(400)
                .text_color(color("foreground_muted"))
        })
        .part(PartName("body".into()), |s| {
            s.py(px(6.0))
                .gap(px(12.0))
                .text_size(length("font_body"))
                .text_color(color("foreground"))
        })
        .part(PartName("footer".into()), |s| s.gap(px(8.0)))
        .part(PartName("close_button".into()), |s| {
            s.w(px(28.0))
                .h(px(28.0))
                .rounded(px(6.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("resize_handle".into()), |s| {
            s.w(px(4.0))
                .bg(transparent)
                .hover(|h| h.bg(color("primary")))
                .pressed(|p| p.bg(color("primary")))
        });

    let floating = StylePatch::default()
        .part(PartName("backdrop".into()), |s| s.p(px(12.0)))
        .part(PartName("surface".into()), |s| {
            s.rounded(px(12.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .shadow(shadow_modal())
        });

    let compact = StylePatch::default()
        .w(px(320.0))
        .h(px(260.0))
        .part(PartName("surface".into()), |s| {
            s.w(px(320.0)).h(px(260.0)).p(px(16.0)).gap(px(12.0))
        });

    let wide = StylePatch::default()
        .w(px(560.0))
        .h(px(440.0))
        .part(PartName("surface".into()), |s| s.w(px(560.0)).h(px(440.0)));

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("floating".into(), floating),
        ("compact".into(), compact),
        ("wide".into(), wide),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "backdrop".into(),
            "surface".into(),
            "header".into(),
            "title".into(),
            "description".into(),
            "body".into(),
            "footer".into(),
            "close_button".into(),
            "resize_handle".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn badge_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .bg(color("primary"))
        .text_color(color("on_primary"))
        .text_size(px(11.0))
        .font_weight(600)
        .rounded(px(999.0));

    let mut variants = BTreeMap::new();
    for (name, foreground) in [
        ("success", "on_success"),
        ("warning", "on_warning"),
        ("error", "on_error"),
        ("info", "on_info"),
        ("accent", "on_accent"),
    ] {
        variants.insert(
            name.into(),
            StylePatch::default()
                .bg(color(name))
                .text_color(color(foreground)),
        );
    }
    variants.insert(
        "neutral".into(),
        StylePatch::default()
            .bg(color("fill_hover"))
            .text_color(color("foreground")),
    );

    Recipe {
        parts: BTreeSet::from(["label".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn toast_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .w(px(360.0))
        .p(px(16.0))
        .rounded(px(16.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .text_color(color("foreground"))
        .text_size(length("font_body"))
        .shadow(shadow_popover())
        .part(PartName("message".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(length("font_body"))
                .font_weight(500)
        })
        .part(PartName("description".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .text_size(px(12.0))
                .font_weight(400)
        })
        .part(PartName("close".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("icon".into()), |s| s.text_color(color("info")));

    let variants = [
        ("info", "info"),
        ("success", "success"),
        ("warning", "warning"),
        ("error", "error"),
        ("loading", "primary"),
    ]
    .into_iter()
    .map(|(name, tone)| {
        (
            name.into(),
            StylePatch::default().part(PartName("icon".into()), move |s| s.text_color(color(tone))),
        )
    })
    .collect();

    Recipe {
        parts: BTreeSet::from([
            "message".into(),
            "description".into(),
            "icon".into(),
            "close".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn tooltip_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .px(px(10.0))
        .py(px(7.0))
        .gap(px(10.0))
        .rounded(px(9.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .text_color(color("foreground"))
        .text_size(px(13.0))
        .shadow(shadow_tooltip())
        .part(PartName("shortcut".into()), |s| {
            s.text_color(color("foreground_muted")).text_size(px(12.0))
        });

    Recipe {
        parts: BTreeSet::from(["shortcut".into()]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn command_palette_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .w(px(560.0))
        .min_w(px(320.0))
        .rounded(px(12.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .shadow(shadow_modal())
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .part(PartName("backdrop".into()), |s| s.bg(color("scrim")))
        .part(PartName("surface".into()), |s| {
            s.w(px(560.0))
                .min_w(px(320.0))
                .rounded(px(12.0))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_modal())
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("search".into()), |s| {
            s.h(px(46.0))
                .px(px(14.0))
                .text_size(px(14.5))
                .text_color(color("foreground"))
        })
        .part(PartName("separator".into()), |s| {
            s.h(px(1.0)).bg(color("edge_subtle"))
        })
        .part(PartName("group".into()), |s| {
            s.min_h(px(26.0))
                .px(px(14.0))
                .pt(px(8.0))
                .pb(px(4.0))
                .text_size(px(11.5))
                .font_weight(600)
                .text_color(color("foreground_muted"))
        })
        .part(PartName("item".into()), |s| {
            s.min_h(px(36.0))
                .px(px(10.0))
                .py(px(7.0))
                .gap(px(10.0))
                .rounded(px(8.0))
                .text_size(length("font_body"))
                .font_weight(500)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|st| st.bg(color("selection")).text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.5))
        })
        .part(PartName("description".into()), |s| {
            s.text_size(px(12.0))
                .font_weight(400)
                .text_color(color("foreground_muted"))
                .selected_style(|st| st.text_color(color("on_selection")).opacity(0.8))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("shortcut".into()), |s| {
            s.px(px(6.0))
                .py(px(2.0))
                .rounded(px(5.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .bg(color("surface"))
                .text_size(px(11.5))
                .font_weight(500)
                .text_color(color("foreground_muted"))
                .selected_style(|st| {
                    st.bg(color("selection"))
                        .border_color(color("selection_edge"))
                        .text_color(color("on_selection"))
                })
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .text_color(color("foreground_muted"))
                .selected_style(|st| st.text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("empty".into()), |s| {
            s.min_h(px(88.0))
                .px(px(16.0))
                .py(px(24.0))
                .text_size(length("font_body"))
                .text_color(color("foreground_muted"))
        })
        .part(PartName("footer".into()), |s| {
            s.px(px(14.0))
                .py(px(8.0))
                .gap(px(12.0))
                .bg(color("surface"))
                .text_size(px(11.5))
                .text_color(color("foreground_muted"))
        });

    let compact = StylePatch::default()
        .w(px(480.0))
        .part(PartName("surface".into()), |s| s.w(px(480.0)))
        .part(PartName("search".into()), |s| s.h(px(40.0)).px(px(12.0)))
        .part(PartName("item".into()), |s| {
            s.min_h(px(30.0)).px(px(8.0)).py(px(5.0)).gap(px(8.0))
        })
        .part(PartName("group".into()), |s| {
            s.min_h(px(22.0)).px(px(12.0)).pt(px(6.0)).pb(px(3.0))
        });

    let wide = StylePatch::default()
        .w(px(680.0))
        .part(PartName("surface".into()), |s| s.w(px(680.0)));

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("compact".into(), compact),
        ("wide".into(), wide),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "backdrop".into(),
            "surface".into(),
            "search".into(),
            "separator".into(),
            "group".into(),
            "item".into(),
            "description".into(),
            "shortcut".into(),
            "icon".into(),
            "empty".into(),
            "footer".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn combobox_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(240.0))
        .min_w(px(140.0))
        .part(PartName("popup".into()), |s| {
            s.p(px(4.0))
                .rounded(length("radius_control"))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_popover())
        })
        .part(PartName("group".into()), |s| {
            s.min_h(px(24.0))
                .px(px(10.0))
                .pt(px(6.0))
                .pb(px(3.0))
                .text_size(px(11.5))
                .font_weight(600)
                .text_color(color("foreground_muted"))
        })
        .part(PartName("option".into()), |s| {
            s.min_h(px(32.0))
                .px(px(10.0))
                .py(px(6.0))
                .gap(px(8.0))
                .rounded(px(6.0))
                .text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|st| {
                    st.bg(color("selection"))
                        .text_color(color("on_selection"))
                        .font_weight(500)
                })
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.55))
        })
        .part(PartName("option_description".into()), |s| {
            s.text_size(px(12.0))
                .font_weight(400)
                .text_color(color("foreground_muted"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("check".into()), |s| {
            s.w(px(14.0))
                .h(px(14.0))
                .text_color(color("on_selection"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .text_color(color("foreground_secondary"))
                .selected_style(|st| st.text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("chevron".into()), |s| {
            s.w(px(14.0))
                .h(px(14.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("empty".into()), |s| {
            s.px(px(12.0))
                .py(px(14.0))
                .text_size(px(13.0))
                .text_color(color("foreground_muted"))
        });

    let variants = BTreeMap::from([
        ("outline".into(), StylePatch::default()),
        (
            "filled".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
                .hover(|s| s.bg(color("fill_hover")).border_color(color("edge_strong")))
                .selected_style(|s| s.bg(color("surface")).border_color(color("primary"))),
        ),
        (
            "subtle".into(),
            StylePatch::default()
                .bg(transparent)
                .border_color(transparent)
                .hover(|s| s.bg(color("fill_hover")).border_color(transparent))
                .selected_style(|s| s.bg(color("fill_hover")).border_color(color("edge"))),
        ),
        (
            "invalid".into(),
            StylePatch::default()
                .border_color(color("error"))
                .hover(|s| s.border_color(color("error_hover")))
                .selected_style(|s| s.border_color(color("error")))
                .focus_visible(|s| {
                    s.border_color(color("error"))
                        .focus_ring_color(color("error").opacity(0.35))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "popup".into(),
            "group".into(),
            "option".into(),
            "option_description".into(),
            "check".into(),
            "icon".into(),
            "chevron".into(),
            "empty".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn tree_view_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(260.0))
        .min_w(px(160.0))
        .h(px(280.0))
        .p(px(4.0))
        .rounded(length("radius_control"))
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge_subtle"))
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .disabled_style(|s| s.opacity(0.65))
        .part(PartName("row".into()), |s| {
            s.min_h(px(28.0))
                .px(px(8.0))
                .gap(px(6.0))
                .rounded(px(6.0))
                .text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|st| {
                    st.bg(color("selection"))
                        .text_color(color("on_selection"))
                        .font_weight(500)
                })
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.55))
        })
        .part(PartName("chevron".into()), |s| {
            s.w(px(14.0))
                .h(px(14.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
                .selected_style(|st| st.text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("icon".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .text_color(color("foreground_secondary"))
                .selected_style(|st| st.text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("label".into()), |s| {
            s.text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .selected_style(|st| st.text_color(color("on_selection")).font_weight(500))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("badge".into()), |s| {
            s.text_size(px(11.5))
                .font_weight(500)
                .text_color(color("foreground_muted"))
                .selected_style(|st| st.text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("indent_guide".into()), |s| {
            s.w(px(1.0)).bg(color("edge_subtle"))
        })
        .part(PartName("checkbox".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .rounded(px(4.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_strong"))
                .bg(color("surface"))
                .text_color(color("on_primary"))
                .hover(|h| h.border_color(color("primary")))
                .selected_style(|st| {
                    st.bg(color("primary"))
                        .border_color(color("primary"))
                        .text_color(color("on_primary"))
                })
                .indeterminate_style(|ind| {
                    ind.bg(color("primary"))
                        .border_color(color("primary"))
                        .text_color(color("on_primary"))
                })
                .disabled_style(|d| d.opacity(0.55))
        })
        .part(PartName("drop_indicator".into()), |s| {
            s.h(px(2.0))
                .bg(color("primary"))
                .border_color(color("primary"))
        })
        .part(PartName("empty".into()), |s| {
            s.px(px(12.0))
                .py(px(20.0))
                .text_size(px(13.0))
                .text_color(color("foreground_muted"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .clear_bg()
                .border(px(0.0))
                .border_color(transparent)
                .p(px(0.0))
                .rounded(px(0.0)),
        ),
        (
            "compact".into(),
            StylePatch::default()
                .part(PartName("row".into()), |s| {
                    s.min_h(px(24.0))
                        .px(px(6.0))
                        .gap(px(5.0))
                        .text_size(px(12.5))
                })
                .part(PartName("label".into()), |s| s.text_size(px(12.5))),
        ),
        (
            "comfortable".into(),
            StylePatch::default()
                .part(PartName("row".into()), |s| {
                    s.min_h(px(34.0))
                        .px(px(10.0))
                        .gap(px(8.0))
                        .text_size(px(14.0))
                })
                .part(PartName("label".into()), |s| s.text_size(px(14.0))),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "row".into(),
            "chevron".into(),
            "icon".into(),
            "label".into(),
            "badge".into(),
            "indent_guide".into(),
            "checkbox".into(),
            "drop_indicator".into(),
            "empty".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn divider_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .gap(px(12.0))
        .part(PartName("line".into()), |s| {
            s.w(px(1.0))
                .h(px(1.0))
                .border_solid()
                .border_color(color("divider"))
                .bg(color("divider"))
        })
        .part(PartName("label".into()), |s| {
            s.text_size(px(12.0))
                .font_weight(500)
                .text_color(color("foreground_muted"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "subtle".into(),
            StylePatch::default().part(PartName("line".into()), |s| {
                s.border_color(color("edge_subtle"))
                    .bg(color("edge_subtle"))
            }),
        ),
        (
            "strong".into(),
            StylePatch::default().part(PartName("line".into()), |s| {
                s.border_color(color("edge")).bg(color("edge"))
            }),
        ),
        (
            "dashed".into(),
            StylePatch::default().part(PartName("line".into()), |s| s.border_dashed()),
        ),
        (
            "dotted".into(),
            StylePatch::default().part(PartName("line".into()), |s| s.border_dotted()),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from(["line".into(), "label".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn tag_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .h(px(26.0))
        .px(px(9.0))
        .gap(px(5.0))
        .rounded(px(6.0))
        .border(px(1.0))
        .border_solid()
        .bg(color("muted_surface"))
        .border_color(color("edge_subtle"))
        .text_color(color("foreground"))
        .text_size(px(12.5))
        .font_weight(500)
        .hover(|s| s.bg(color("fill_hover")).border_color(color("edge")))
        .pressed(|s| {
            s.bg(color("fill_pressed"))
                .border_color(color("edge_strong"))
        })
        .selected_style(|s| {
            s.bg(color("selection"))
                .border_color(color("selection_edge"))
                .text_color(color("on_selection"))
        })
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .disabled_style(|s| s.opacity(0.45))
        .part(PartName("label".into()), |s| {
            s.text_size(px(12.5)).font_weight(500)
        })
        .part(PartName("icon".into()), |s| s.w(px(13.0)).h(px(13.0)))
        .part(PartName("close_button".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .rounded(px(4.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        });

    let mut variants = BTreeMap::from([
        ("neutral".into(), StylePatch::default()),
        (
            "outline".into(),
            StylePatch::default()
                .bg(transparent)
                .border_color(color("edge"))
                .text_color(color("foreground"))
                .hover(|s| s.bg(color("fill_hover")).border_color(color("edge_strong"))),
        ),
    ]);

    for (name, bg_tok, fg_tok, edge_tok) in [
        (
            "primary",
            "primary_subtle",
            "primary_foreground",
            "primary_edge",
        ),
        (
            "accent",
            "accent_subtle",
            "accent_foreground",
            "accent_edge",
        ),
        (
            "success",
            "success_subtle",
            "success_foreground",
            "success_edge",
        ),
        (
            "warning",
            "warning_subtle",
            "warning_foreground",
            "warning_edge",
        ),
        ("error", "error_subtle", "error_foreground", "error_edge"),
        ("info", "info_subtle", "info_foreground", "info_edge"),
    ] {
        variants.insert(
            name.into(),
            StylePatch::default()
                .bg(color(bg_tok))
                .border_color(color(edge_tok))
                .text_color(color(fg_tok))
                .part(PartName("close_button".into()), move |s| {
                    s.text_color(color(fg_tok)).hover(move |h| {
                        h.bg(color(edge_tok).opacity(0.35))
                            .text_color(color(fg_tok))
                    })
                }),
        );
    }

    Recipe {
        parts: BTreeSet::from(["label".into(), "icon".into(), "close_button".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn breadcrumb_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .gap(px(4.0))
        .text_size(px(13.5))
        .part(PartName("item".into()), |s| {
            s.h(px(26.0))
                .px(px(6.0))
                .gap(px(5.0))
                .rounded(px(6.0))
                .text_size(px(13.5))
                .font_weight(400)
                .text_color(color("foreground_secondary"))
                .bg(transparent)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.6))
        })
        .part(PartName("current".into()), |s| {
            s.h(px(26.0))
                .px(px(6.0))
                .gap(px(5.0))
                .rounded(px(6.0))
                .text_size(px(13.5))
                .font_weight(600)
                .text_color(color("foreground"))
        })
        .part(PartName("separator".into()), |s| {
            s.text_size(px(12.0)).text_color(color("foreground_muted"))
        })
        .part(PartName("icon".into()), |s| s.w(px(14.0)).h(px(14.0)))
        .part(PartName("ellipsis".into()), |s| {
            s.h(px(26.0))
                .min_w(px(26.0))
                .px(px(6.0))
                .rounded(px(6.0))
                .text_size(px(13.0))
                .font_weight(500)
                .text_color(color("foreground_secondary"))
                .bg(transparent)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "subtle".into(),
            StylePatch::default().part(PartName("item".into()), |s| {
                s.text_color(color("foreground_muted"))
            }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "item".into(),
            "current".into(),
            "separator".into(),
            "icon".into(),
            "ellipsis".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn number_input_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(160.0))
        .min_w(px(88.0))
        .h(length("control_height"))
        .text_size(length("font_body"))
        .font_weight(400)
        .rounded(length("radius_control"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .bg(color("surface"))
        .hover(|s| s.border_color(color("edge_strong")))
        .focus_visible(|s| {
            s.border_color(color("primary"))
                .focus_ring_color(color("focus"))
        })
        .disabled_style(|s| {
            s.bg(color("surface_disabled"))
                .text_color(color("foreground_disabled"))
                .border_color(color("edge_subtle"))
                .opacity(0.65)
        })
        .part(PartName("input".into()), |s| {
            s.px(px(10.0))
                .text_size(length("font_body"))
                .text_color(color("foreground"))
        })
        .part(PartName("placeholder".into()), |s| {
            s.text_color(color("placeholder"))
        })
        .part(PartName("caret".into()), |s| {
            s.text_color(color("primary")).w(px(1.5))
        })
        .part(PartName("selection".into()), |s| s.bg(color("selection")))
        .part(PartName("prefix".into()), |s| {
            s.px(px(8.0))
                .text_size(px(12.5))
                .font_weight(500)
                .text_color(color("foreground_muted"))
                .hover(|h| h.text_color(color("foreground")))
        })
        .part(PartName("suffix".into()), |s| {
            s.pr(px(8.0))
                .text_size(px(12.5))
                .font_weight(400)
                .text_color(color("foreground_muted"))
        })
        .part(PartName("stepper".into()), |s| {
            s.w(px(24.0))
                .border_color(color("edge_subtle"))
                .bg(color("surface"))
        })
        .part(PartName("stepper_button".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .bg(transparent)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.45))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "invalid".into(),
            StylePatch::default()
                .border_color(color("error"))
                .hover(|s| s.border_color(color("error_hover")))
                .focus_visible(|s| {
                    s.border_color(color("error"))
                        .focus_ring_color(color("error").opacity(0.35))
                }),
        ),
        (
            "filled".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
                .hover(|s| s.bg(color("fill_hover")).border_color(color("edge_strong"))),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "input".into(),
            "placeholder".into(),
            "caret".into(),
            "selection".into(),
            "prefix".into(),
            "suffix".into(),
            "stepper".into(),
            "stepper_button".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn table_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(640.0))
        .h(px(320.0))
        .min_w(px(200.0))
        .min_h(px(120.0))
        .rounded(length("radius_control"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .bg(color("surface"))
        .text_color(color("foreground"))
        .focus_visible(|s| s.focus_ring_color(color("focus")))
        .disabled_style(|s| s.opacity(0.6))
        .part(PartName("header".into()), |s| {
            s.h(px(36.0))
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
        })
        .part(PartName("header_cell".into()), |s| {
            s.px(px(12.0))
                .gap(px(6.0))
                .text_size(px(12.5))
                .font_weight(600)
                .text_color(color("foreground_secondary"))
                .bg(transparent)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
        })
        .part(PartName("resize_handle".into()), |s| {
            s.w(px(6.0))
                .bg(color("primary"))
                .border_color(color("edge"))
        })
        .part(PartName("row".into()), |s| {
            s.h(px(34.0))
                .bg(transparent)
                .border_color(color("edge_subtle"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|st| st.bg(color("selection")).text_color(color("on_selection")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.opacity(0.5))
        })
        .part(PartName("cell".into()), |s| {
            s.px(px(12.0))
                .text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .selected_style(|st| st.text_color(color("on_selection")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("checkbox".into()), |s| {
            s.w(px(15.0))
                .h(px(15.0))
                .rounded(px(4.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_strong"))
                .bg(color("surface"))
                .text_color(color("on_primary"))
                .hover(|h| h.border_color(color("primary")))
                .selected_style(|st| {
                    st.bg(color("primary"))
                        .border_color(color("primary"))
                        .text_color(color("on_primary"))
                })
                .indeterminate_style(|ind| {
                    ind.bg(color("primary"))
                        .border_color(color("primary"))
                        .text_color(color("on_primary"))
                })
                .disabled_style(|d| d.opacity(0.55))
        })
        .part(PartName("empty".into()), |s| {
            s.px(px(16.0))
                .py(px(28.0))
                .text_size(px(13.0))
                .text_color(color("foreground_muted"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .clear_bg()
                .border(px(0.0))
                .border_color(transparent)
                .rounded(px(0.0)),
        ),
        (
            "compact".into(),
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
        (
            "comfortable".into(),
            StylePatch::default()
                .part(PartName("header".into()), |s| s.h(px(42.0)))
                .part(PartName("row".into()), |s| s.h(px(42.0)))
                .part(PartName("cell".into()), |s| {
                    s.px(px(14.0)).text_size(px(14.0))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "header".into(),
            "header_cell".into(),
            "resize_handle".into(),
            "row".into(),
            "cell".into(),
            "checkbox".into(),
            "empty".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn pagination_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .gap(px(6.0))
        .text_size(px(13.0))
        .part(PartName("item".into()), |s| {
            s.min_w(px(30.0))
                .h(px(30.0))
                .px(px(8.0))
                .rounded(length("radius_control"))
                .text_size(px(13.0))
                .font_weight(500)
                .text_color(color("foreground_secondary"))
                .bg(transparent)
                .border(px(1.0))
                .border_solid()
                .border_color(transparent)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.55))
        })
        .part(PartName("active_item".into()), |s| {
            s.min_w(px(30.0))
                .h(px(30.0))
                .px(px(8.0))
                .rounded(length("radius_control"))
                .text_size(px(13.0))
                .font_weight(600)
                .text_color(color("on_primary"))
                .bg(color("primary"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("primary"))
                .hover(|h| {
                    h.bg(color("primary_hover"))
                        .border_color(color("primary_hover"))
                })
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.opacity(0.6))
        })
        .part(PartName("nav_button".into()), |s| {
            s.w(px(30.0))
                .h(px(30.0))
                .rounded(length("radius_control"))
                .text_size(px(13.0))
                .text_color(color("foreground_secondary"))
                .bg(transparent)
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .hover(|h| {
                    h.bg(color("fill_hover"))
                        .text_color(color("foreground"))
                        .border_color(color("edge"))
                })
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| {
                    d.text_color(color("foreground_disabled"))
                        .border_color(color("edge_subtle"))
                        .opacity(0.45)
                })
        })
        .part(PartName("ellipsis".into()), |s| {
            s.min_w(px(28.0))
                .h(px(30.0))
                .px(px(4.0))
                .rounded(length("radius_control"))
                .text_size(px(13.0))
                .font_weight(500)
                .text_color(color("foreground_muted"))
                .bg(transparent)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.5))
        })
        .part(PartName("summary".into()), |s| {
            s.text_size(px(12.5))
                .text_color(color("foreground_secondary"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "outlined".into(),
            StylePatch::default()
                .part(PartName("item".into()), |s| {
                    s.bg(color("surface")).border_color(color("edge"))
                })
                .part(PartName("nav_button".into()), |s| {
                    s.bg(color("surface")).border_color(color("edge"))
                })
                .part(PartName("active_item".into()), |s| {
                    s.bg(color("selection"))
                        .text_color(color("on_selection"))
                        .border_color(color("primary"))
                        .hover(|h| {
                            h.bg(color("selection"))
                                .border_color(color("primary_hover"))
                        })
                }),
        ),
        (
            "ghost".into(),
            StylePatch::default()
                .part(PartName("nav_button".into()), |s| {
                    s.border_color(transparent)
                        .hover(|h| {
                            h.bg(color("fill_hover"))
                                .text_color(color("foreground"))
                                .border_color(transparent)
                        })
                        .disabled_style(|d| {
                            d.text_color(color("foreground_disabled"))
                                .border_color(transparent)
                                .opacity(0.45)
                        })
                })
                .part(PartName("active_item".into()), |s| {
                    s.bg(color("selection"))
                        .text_color(color("on_selection"))
                        .border_color(transparent)
                        .hover(|h| h.bg(color("selection")).border_color(transparent))
                }),
        ),
        (
            "pill".into(),
            StylePatch::default()
                .part(PartName("item".into()), |s| s.rounded(px(999.0)))
                .part(PartName("active_item".into()), |s| s.rounded(px(999.0)))
                .part(PartName("nav_button".into()), |s| s.rounded(px(999.0)))
                .part(PartName("ellipsis".into()), |s| s.rounded(px(999.0))),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "item".into(),
            "active_item".into(),
            "nav_button".into(),
            "ellipsis".into(),
            "summary".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn alert_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .px(px(14.0))
        .py(px(12.0))
        .gap(px(12.0))
        .rounded(px(10.0))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .bg(color("muted_surface"))
        .text_color(color("foreground"))
        .part(PartName("icon".into()), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .text_color(color("foreground_secondary"))
        })
        .part(PartName("title".into()), |s| {
            s.text_size(px(13.5))
                .font_weight(600)
                .text_color(color("foreground"))
        })
        .part(PartName("description".into()), |s| {
            s.text_size(px(13.0))
                .font_weight(400)
                .text_color(color("foreground_secondary"))
        })
        .part(PartName("actions".into()), |s| s.gap(px(8.0)))
        .part(PartName("close_button".into()), |s| {
            s.w(px(24.0))
                .h(px(24.0))
                .rounded(px(6.0))
                .bg(transparent)
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        });

    let variants = BTreeMap::from([
        ("neutral".into(), StylePatch::default()),
        (
            "info".into(),
            StylePatch::default()
                .bg(color("info_subtle"))
                .border_color(color("info_edge"))
                .part(PartName("icon".into()), |s| {
                    s.text_color(color("info_foreground"))
                }),
        ),
        (
            "success".into(),
            StylePatch::default()
                .bg(color("success_subtle"))
                .border_color(color("success_edge"))
                .part(PartName("icon".into()), |s| {
                    s.text_color(color("success_foreground"))
                }),
        ),
        (
            "warning".into(),
            StylePatch::default()
                .bg(color("warning_subtle"))
                .border_color(color("warning_edge"))
                .part(PartName("icon".into()), |s| {
                    s.text_color(color("warning_foreground"))
                }),
        ),
        (
            "error".into(),
            StylePatch::default()
                .bg(color("error_subtle"))
                .border_color(color("error_edge"))
                .part(PartName("icon".into()), |s| {
                    s.text_color(color("error_foreground"))
                }),
        ),
        (
            "solid".into(),
            StylePatch::default()
                .bg(color("primary"))
                .border_color(color("primary"))
                .text_color(color("on_primary"))
                .part(PartName("icon".into()), |s| {
                    s.text_color(color("on_primary"))
                })
                .part(PartName("title".into()), |s| {
                    s.text_color(color("on_primary"))
                })
                .part(PartName("description".into()), |s| {
                    s.text_color(color("on_primary").opacity(0.9))
                })
                .part(PartName("close_button".into()), |s| {
                    s.text_color(color("on_primary").opacity(0.85)).hover(|h| {
                        h.bg(color("on_primary").opacity(0.16))
                            .text_color(color("on_primary"))
                    })
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "icon".into(),
            "title".into(),
            "description".into(),
            "actions".into(),
            "close_button".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn empty_state_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .px(px(28.0))
        .py(px(32.0))
        .gap(px(14.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_solid()
        .border_color(transparent)
        .bg(transparent)
        .text_color(color("foreground"))
        .part(PartName("icon".into()), |s| {
            s.w(px(48.0))
                .h(px(48.0))
                .rounded(px(24.0))
                .bg(color("muted_surface"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .text_color(color("foreground_secondary"))
        })
        .part(PartName("title".into()), |s| {
            s.text_size(px(15.0))
                .font_weight(600)
                .text_color(color("foreground"))
        })
        .part(PartName("description".into()), |s| {
            s.text_size(px(13.0))
                .font_weight(400)
                .text_color(color("foreground_secondary"))
        })
        .part(PartName("actions".into()), |s| s.gap(px(8.0)));

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "card".into(),
            StylePatch::default()
                .bg(color("surface"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge")),
        ),
        (
            "dashed".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border(px(1.0))
                .border_dashed()
                .border_color(color("edge_strong")),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "icon".into(),
            "title".into(),
            "description".into(),
            "actions".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn skeleton_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .gap(px(8.0))
        .rounded(length("radius_control"))
        .bg(color("fill_hover"))
        .text_color(color("surface"))
        .part(PartName("block".into()), |s| {
            s.rounded(length("radius_control"))
                .bg(color("fill_hover"))
                .text_color(color("surface"))
        })
        .part(PartName("line".into()), |s| {
            s.h(px(13.0))
                .rounded(px(6.0))
                .bg(color("fill_hover"))
                .text_color(color("surface"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "subtle".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .text_color(color("fill_hover"))
                .part(PartName("block".into()), |s| {
                    s.bg(color("muted_surface")).text_color(color("fill_hover"))
                })
                .part(PartName("line".into()), |s| {
                    s.bg(color("muted_surface")).text_color(color("fill_hover"))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from(["block".into(), "line".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn avatar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(34.0))
        .h(px(34.0))
        .rounded(px(999.0))
        .border(px(1.0))
        .border_solid()
        .border_color(transparent)
        .bg(color("fill_hover"))
        .text_color(color("foreground_secondary"))
        .part(PartName("fallback".into()), |s| {
            s.text_size(px(13.0))
                .font_weight(600)
                .text_color(color("foreground_secondary"))
        })
        .part(PartName("image".into()), |s| s.opacity(1.0))
        .part(PartName("status".into()), |s| {
            s.w(px(10.0))
                .h(px(10.0))
                .rounded(px(999.0))
                .border(px(2.0))
                .border_solid()
                .border_color(color("surface"))
                .bg(color("success"))
        })
        .part(PartName("overflow".into()), |s| {
            s.bg(color("muted_surface"))
                .border(px(2.0))
                .border_solid()
                .border_color(color("surface"))
                .text_size(px(12.0))
                .font_weight(600)
                .text_color(color("foreground_secondary"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "subtle".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
                .part(PartName("fallback".into()), |s| {
                    s.text_color(color("foreground_secondary"))
                }),
        ),
        (
            "primary".into(),
            StylePatch::default()
                .bg(color("selection"))
                .border_color(color("selection_edge"))
                .part(PartName("fallback".into()), |s| {
                    s.text_color(color("on_selection"))
                }),
        ),
        (
            "accent".into(),
            StylePatch::default()
                .bg(color("accent_subtle"))
                .border_color(color("accent_edge"))
                .part(PartName("fallback".into()), |s| {
                    s.text_color(color("accent_foreground"))
                }),
        ),
        (
            "bordered".into(),
            StylePatch::default()
                .bg(color("surface"))
                .border(px(1.5))
                .border_solid()
                .border_color(color("edge_strong"))
                .part(PartName("fallback".into()), |s| {
                    s.text_color(color("foreground"))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "fallback".into(),
            "image".into(),
            "status".into(),
            "overflow".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn color_picker_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(296.0))
        .p(px(14.0))
        .gap(px(12.0))
        .rounded(px(12.0))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .bg(color("surface"))
        .text_color(color("foreground"))
        .disabled_style(|d| d.opacity(0.55))
        .part(PartName("area".into()), |s| {
            s.h(px(220.0))
                .rounded(px(8.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("hue_track".into()), |s| {
            s.w(px(24.0))
                .h(px(24.0))
                .rounded(px(12.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("marker".into()), |s| {
            s.w(px(16.0)).h(px(16.0)).border_color(solor::rgb(0xffffff))
        })
        .part(PartName("alpha_track".into()), |s| {
            s.h(px(18.0))
                .rounded(px(9.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("trigger".into()), |s| {
            s.h(px(36.0))
                .px(px(6.0))
                .gap(px(8.0))
                .rounded(px(8.0))
                .bg(color("surface"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .text_size(px(13.5))
                .font_weight(500)
                .text_color(color("foreground"))
                .hover(|h| h.border_color(color("edge_strong")))
                .selected_style(|sel| sel.border_color(color("primary")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .disabled_style(|d| d.opacity(0.5))
        })
        .part(PartName("swatch".into()), |s| {
            s.w(px(24.0))
                .h(px(24.0))
                .rounded(px(6.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .p(px(0.0))
                .rounded(px(0.0))
                .bg(transparent)
                .border_color(transparent),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "area".into(),
            "hue_track".into(),
            "marker".into(),
            "alpha_track".into(),
            "trigger".into(),
            "swatch".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn zoom_view_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .rounded(px(12.0))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .bg(color("muted_surface"))
        .focus_visible(|f| f.focus_ring_color(color("focus")))
        .part(PartName("viewport".into()), |s| {
            s.rounded(px(12.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .bg(color("muted_surface"))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("content".into()), |s| {
            s.bg(transparent).border_color(transparent)
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .rounded(px(0.0))
                .border(px(0.0))
                .border_color(transparent)
                .bg(transparent)
                .part(PartName("viewport".into()), |s| {
                    s.rounded(px(0.0))
                        .border(px(0.0))
                        .border_color(transparent)
                        .bg(transparent)
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from(["viewport".into(), "content".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn reorderable_list_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .p(px(4.0))
        .gap(px(8.0))
        .rounded(px(10.0))
        .bg(transparent)
        .border(px(0.0))
        .border_color(transparent)
        .text_color(color("foreground"))
        .part(PartName("viewport".into()), |s| {
            s.p(px(4.0)).gap(px(8.0)).rounded(px(10.0)).bg(transparent)
        })
        .part(PartName("row".into()), |s| {
            s.rounded(px(10.0))
                .bg(color("surface"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
                .selected_style(|sel| {
                    sel.border_color(color("primary"))
                        .bg(color("accent_subtle"))
                        .shadow(shadow_handle())
                })
        })
        .part(PartName("handle".into()), |s| {
            s.p(px(6.0))
                .rounded(px(6.0))
                .text_color(color("foreground_secondary"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
        })
        .part(PartName("indicator".into()), |s| {
            s.h(px(2.0)).rounded(px(1.0)).bg(color("primary"))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default().part(PartName("row".into()), |s| {
                s.bg(transparent)
                    .border(px(0.0))
                    .border_color(transparent)
                    .rounded(px(8.0))
            }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "viewport".into(),
            "row".into(),
            "handle".into(),
            "indicator".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn calendar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let root_style = StylePatch::default()
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .rounded(px(12.0))
        .p(px(12.0))
        .gap(px(8.0))
        .text_color(color("foreground"))
        .focus_visible(|f| f.focus_ring_color(color("focus")));

    let base = root_style
        .clone()
        .part(PartName("root".into()), move |_| root_style)
        .part(PartName("header".into()), |s| {
            s.gap(px(4.0)).text_color(color("foreground"))
        })
        .part(PartName("nav_button".into()), |s| {
            s.rounded(px(8.0))
                .bg(transparent)
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("weekday_header".into()), |s| {
            s.text_color(color("foreground_muted"))
        })
        .part(PartName("day_cell".into()), |s| {
            s.rounded(px(8.0))
                .bg(transparent)
                .text_color(color("foreground"))
                .border_color(color("primary"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|sel| sel.bg(color("primary")).text_color(color("on_primary")))
                .indeterminate_style(|rng| {
                    rng.bg(color("primary").opacity(0.14))
                        .text_color(color("foreground"))
                })
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.45))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("day_label".into()), |s| {
            s.text_color(color("foreground_muted"))
        })
        .part(PartName("footer".into()), |s| {
            s.border_color(color("edge")).gap(px(8.0))
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .bg(transparent)
                .border(px(0.0))
                .border_color(transparent)
                .rounded(px(0.0))
                .p(px(0.0))
                .part(PartName("root".into()), |s| {
                    s.bg(transparent)
                        .border(px(0.0))
                        .border_color(transparent)
                        .rounded(px(0.0))
                        .p(px(0.0))
                }),
        ),
        (
            "compact".into(),
            StylePatch::default()
                .p(px(8.0))
                .gap(px(6.0))
                .part(PartName("root".into()), |s| s.p(px(8.0)).gap(px(6.0))),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "root".into(),
            "header".into(),
            "nav_button".into(),
            "weekday_header".into(),
            "day_cell".into(),
            "day_label".into(),
            "footer".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn date_picker_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let trigger_style = StylePatch::default()
        .h(length("control_height"))
        .px(px(10.0))
        .gap(px(8.0))
        .rounded(length("radius_control"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .bg(color("surface"))
        .text_color(color("foreground"))
        .hover(|h| h.border_color(color("edge_strong")).bg(color("fill_hover")))
        .selected_style(|sel| sel.border_color(color("primary")))
        .disabled_style(|d| {
            d.bg(color("surface_disabled"))
                .text_color(color("foreground_disabled"))
                .border_color(color("edge_subtle"))
                .opacity(0.6)
        })
        .focus_visible(|f| f.focus_ring_color(color("focus")));

    let base = trigger_style
        .clone()
        .part(PartName("trigger".into()), move |_| trigger_style)
        .part(PartName("value".into()), |s| {
            s.text_color(color("foreground"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("placeholder".into()), |s| {
            s.text_color(color("placeholder"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("icon".into()), |s| {
            s.text_color(color("foreground_muted"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("clear_button".into()), |s| {
            s.rounded(px(4.0))
                .bg(transparent)
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
        })
        .part(PartName("popup".into()), |s| {
            s.rounded(px(12.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .bg(color("surface_raised"))
                .shadow(shadow_popover())
        });

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("outlined".into(), StylePatch::default()),
        (
            "ghost".into(),
            StylePatch::default()
                .bg(transparent)
                .border_color(transparent)
                .hover(|h| h.bg(color("fill_hover")).border_color(transparent))
                .part(PartName("trigger".into()), |s| {
                    s.bg(transparent)
                        .border_color(transparent)
                        .hover(|h| h.bg(color("fill_hover")).border_color(transparent))
                }),
        ),
        (
            "subtle".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
                .hover(|h| h.bg(color("fill_hover")).border_color(color("edge_strong")))
                .part(PartName("trigger".into()), |s| {
                    s.bg(color("muted_surface"))
                        .border_color(color("edge_subtle"))
                        .hover(|h| h.bg(color("fill_hover")).border_color(color("edge_strong")))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "trigger".into(),
            "value".into(),
            "placeholder".into(),
            "icon".into(),
            "clear_button".into(),
            "popup".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn year_calendar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let root_style = StylePatch::default()
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .rounded(px(12.0))
        .p(px(16.0))
        .gap(px(12.0))
        .text_color(color("foreground"));

    let base = root_style
        .clone()
        .part(PartName("root".into()), move |_| root_style)
        .part(PartName("header".into()), |s| {
            s.gap(px(8.0)).text_color(color("foreground"))
        })
        .part(PartName("nav_button".into()), |s| {
            s.rounded(px(8.0))
                .bg(transparent)
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("month_card".into()), |s| {
            s.rounded(px(12.0))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .bg(color("surface"))
                .p(px(12.0))
                .hover(|h| {
                    h.border_color(color("edge_strong"))
                        .bg(color("surface_raised"))
                })
        })
        .part(PartName("month_header".into()), |s| {
            s.text_color(color("foreground"))
                .hover(|h| h.text_color(color("primary")))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("weekday_header".into()), |s| {
            s.text_color(color("foreground_muted"))
        })
        .part(PartName("day_cell".into()), |s| {
            s.rounded(px(6.0))
                .bg(transparent)
                .text_color(color("foreground"))
                .border_color(color("primary"))
                .hover(|h| h.bg(color("fill_hover")))
                .selected_style(|sel| sel.bg(color("primary")).text_color(color("on_primary")))
                .indeterminate_style(|rng| {
                    rng.bg(color("primary").opacity(0.14))
                        .text_color(color("foreground"))
                })
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.45))
                .focus_visible(|f| f.focus_ring_color(color("focus")))
        })
        .part(PartName("event_dot".into()), |s| s.bg(color("primary")));

    let variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .bg(transparent)
                .border(px(0.0))
                .border_color(transparent)
                .rounded(px(0.0))
                .p(px(0.0))
                .part(PartName("root".into()), |s| {
                    s.bg(transparent)
                        .border(px(0.0))
                        .border_color(transparent)
                        .rounded(px(0.0))
                        .p(px(0.0))
                }),
        ),
        (
            "compact".into(),
            StylePatch::default()
                .p(px(10.0))
                .gap(px(8.0))
                .part(PartName("root".into()), |s| s.p(px(10.0)).gap(px(8.0)))
                .part(PartName("month_card".into()), |s| {
                    s.p(px(8.0)).rounded(px(10.0))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "root".into(),
            "header".into(),
            "nav_button".into(),
            "month_card".into(),
            "month_header".into(),
            "weekday_header".into(),
            "day_cell".into(),
            "event_dot".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn tags_input_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(320.0))
        .min_w(px(160.0))
        .min_h(px(36.0))
        .px(px(8.0))
        .py(px(4.0))
        .gap(px(6.0))
        .rounded(length("radius_control"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .bg(color("surface"))
        .hover(|s| s.border_color(color("edge_strong")))
        .selected_style(|s| s.border_color(color("primary")))
        .focus_visible(|s| {
            s.border_color(color("primary"))
                .focus_ring_color(color("focus"))
        })
        .disabled_style(|s| {
            s.bg(color("surface_disabled"))
                .text_color(color("foreground_disabled"))
                .border_color(color("edge_subtle"))
                .opacity(0.65)
        })
        .part(PartName("tag".into()), |s| {
            s.h(px(24.0))
                .pl(px(8.0))
                .pr(px(4.0))
                .gap(px(4.0))
                .rounded(px(6.0))
                .border(px(1.0))
                .border_solid()
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
                .text_color(color("foreground"))
                .text_size(px(12.5))
                .font_weight(500)
                .hover(|h| h.bg(color("fill_hover")).border_color(color("edge")))
                .selected_style(|sel| {
                    sel.bg(color("selection"))
                        .border_color(color("selection_edge"))
                        .text_color(color("on_selection"))
                })
                .disabled_style(|d| d.opacity(0.6))
        })
        .part(PartName("tag_label".into()), |s| {
            s.text_size(px(12.5)).font_weight(500)
        })
        .part(PartName("tag_remove".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .rounded(px(4.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_pressed")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .selected_style(|sel| sel.text_color(color("on_selection")))
        })
        .part(PartName("input".into()), |s| {
            s.min_w(px(88.0))
                .text_size(px(13.5))
                .font_weight(400)
                .text_color(color("foreground"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("placeholder".into()), |s| {
            s.text_color(color("placeholder"))
        })
        .part(PartName("caret".into()), |s| {
            s.text_color(color("primary")).w(px(1.5))
        })
        .part(PartName("selection".into()), |s| s.bg(color("selection")))
        .part(PartName("clear_button".into()), |s| {
            s.w(px(20.0))
                .h(px(20.0))
                .rounded(px(4.0))
                .text_color(color("foreground_muted"))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
        })
        .part(PartName("popup".into()), |s| {
            s.p(px(4.0))
                .rounded(length("radius_control"))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge_subtle"))
                .shadow(shadow_popover())
        })
        .part(PartName("group".into()), |s| {
            s.min_h(px(24.0))
                .px(px(10.0))
                .pt(px(6.0))
                .pb(px(3.0))
                .text_size(px(11.5))
                .font_weight(600)
                .text_color(color("foreground_muted"))
        })
        .part(PartName("option".into()), |s| {
            s.min_h(px(32.0))
                .px(px(10.0))
                .py(px(6.0))
                .gap(px(8.0))
                .rounded(px(6.0))
                .text_size(length("font_body"))
                .font_weight(400)
                .text_color(color("foreground"))
                .hover(|h| h.bg(color("fill_hover")))
                .disabled_style(|d| d.text_color(color("foreground_disabled")).opacity(0.55))
        })
        .part(PartName("option_description".into()), |s| {
            s.text_size(px(12.0))
                .font_weight(400)
                .text_color(color("foreground_muted"))
                .disabled_style(|d| d.text_color(color("foreground_disabled")))
        })
        .part(PartName("empty".into()), |s| {
            s.px(px(12.0))
                .py(px(14.0))
                .text_size(px(13.0))
                .text_color(color("foreground_muted"))
        });

    let variants = BTreeMap::from([
        ("outline".into(), StylePatch::default()),
        (
            "filled".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border_color(color("edge_subtle"))
                .hover(|s| s.bg(color("fill_hover")).border_color(color("edge_strong")))
                .selected_style(|s| s.bg(color("surface")).border_color(color("primary"))),
        ),
        (
            "subtle".into(),
            StylePatch::default()
                .bg(transparent)
                .border_color(transparent)
                .hover(|s| s.bg(color("fill_hover")).border_color(transparent))
                .selected_style(|s| s.bg(color("fill_hover")).border_color(color("edge"))),
        ),
        (
            "invalid".into(),
            StylePatch::default()
                .border_color(color("error"))
                .hover(|s| s.border_color(color("error_hover")))
                .selected_style(|s| s.border_color(color("error")))
                .focus_visible(|s| {
                    s.border_color(color("error"))
                        .focus_ring_color(color("error").opacity(0.35))
                }),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from([
            "tag".into(),
            "tag_label".into(),
            "tag_remove".into(),
            "input".into(),
            "placeholder".into(),
            "caret".into(),
            "selection".into(),
            "clear_button".into(),
            "popup".into(),
            "group".into(),
            "option".into(),
            "option_description".into(),
            "empty".into(),
        ]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn navigation_rail_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .w(px(200.0))
        .p(px(10.0))
        .gap(px(4.0))
        .rounded(px(12.0))
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .part(PartName("item".into()), |s| {
            s.h(px(38.0))
                .px(px(12.0))
                .gap(px(10.0))
                .rounded(length("radius_control"))
                .bg(transparent)
                .text_color(color("foreground_secondary"))
                .text_size(length("font_body"))
                .font_weight(500)
                .ripple(crate::style::RippleMode::None)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .selected_style(|st| {
                    st.bg(color("primary_subtle"))
                        .text_color(color("primary_foreground"))
                        .font_weight(600)
                })
                .focus_visible(|f| {
                    f.focus_ring_color(color("focus"))
                        .focus_ring_width(px(2.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.opacity(0.45))
        });

    Recipe {
        parts: BTreeSet::from(["item".into()]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn floating_toolbar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .p(px(5.0))
        .gap(px(4.0))
        .rounded(px(12.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .shadow(shadow_popover())
        .part(PartName("item".into()), |s| {
            s.h(px(34.0))
                .px(px(12.0))
                .gap(px(6.0))
                .rounded(length("radius_control"))
                .bg(transparent)
                .text_color(color("foreground_secondary"))
                .text_size(px(13.0))
                .font_weight(500)
                .ripple(crate::style::RippleMode::None)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .selected_style(|st| {
                    st.bg(color("primary"))
                        .text_color(color("on_primary"))
                        .px(px(14.0))
                })
                .focus_visible(|f| {
                    f.focus_ring_color(color("focus"))
                        .focus_ring_width(px(2.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.opacity(0.45))
        });

    Recipe {
        parts: BTreeSet::from(["item".into()]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn fab_menu_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .part(PartName("trigger".into()), |s| {
            s.w(px(48.0))
                .h(px(48.0))
                .rounded(px(12.0))
                .bg(color("primary"))
                .text_color(color("on_primary"))
                .shadow(shadow_popover())
                .ripple(crate::style::RippleMode::None)
                .hover(|h| h.bg(color("primary_hover")))
                .pressed(|p| p.bg(color("primary_pressed")))
                .selected_style(|st| st.rounded(px(14.0)))
                .focus_visible(|f| {
                    f.focus_ring_color(color("focus"))
                        .focus_ring_width(px(2.0))
                        .focus_ring_offset(px(2.0))
                })
        })
        .part(PartName("item".into()), |s| {
            s.h(px(38.0))
                .px(px(14.0))
                .gap(px(8.0))
                .rounded(length("radius_control"))
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_solid()
                .border_color(color("edge"))
                .text_color(color("foreground"))
                .text_size(length("font_body"))
                .font_weight(500)
                .shadow(shadow_control())
                .ripple(crate::style::RippleMode::None)
                .hover(|h| h.bg(color("fill_hover")))
                .pressed(|p| p.bg(color("fill_pressed")))
        });

    Recipe {
        parts: BTreeSet::from(["trigger".into(), "item".into()]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn loading_indicator_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .w(px(48.0))
        .h(px(48.0))
        .bg(color("primary_subtle"))
        .text_color(color("primary"));

    Recipe {
        parts: BTreeSet::new(),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn card_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .p(px(16.0))
        .gap(px(10.0))
        .rounded(px(12.0))
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .ripple(crate::style::RippleMode::None)
        .hover(|h| h.border_color(color("edge_strong")))
        .pressed(|p| p.bg(color("fill_pressed")))
        .focus_visible(|f| {
            f.focus_ring_color(color("focus"))
                .focus_ring_width(px(2.0))
                .focus_ring_offset(px(2.0))
        })
        .part(PartName("title".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(px(15.0))
                .font_weight(600)
        })
        .part(PartName("subtitle".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .text_size(length("font_body"))
                .font_weight(400)
        });

    let variants = BTreeMap::from([
        ("outlined".into(), StylePatch::default()),
        (
            "elevated".into(),
            StylePatch::default()
                .bg(color("surface_raised"))
                .border(px(1.0))
                .border_color(color("edge_subtle"))
                .shadow(shadow_popover()),
        ),
        (
            "filled".into(),
            StylePatch::default()
                .bg(color("muted_surface"))
                .border(px(0.0))
                .border_color(transparent),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from(["title".into(), "subtitle".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn list_item_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .min_h(px(44.0))
        .px(px(12.0))
        .py(px(8.0))
        .gap(px(12.0))
        .rounded(length("radius_control"))
        .bg(transparent)
        .text_color(color("foreground"))
        .ripple(crate::style::RippleMode::None)
        .hover(|h| h.bg(color("fill_hover")))
        .pressed(|p| p.bg(color("fill_pressed")))
        .selected_style(|st| {
            st.bg(color("primary_subtle"))
                .text_color(color("primary_foreground"))
        })
        .focus_visible(|f| {
            f.focus_ring_color(color("focus"))
                .focus_ring_width(px(2.0))
                .focus_ring_offset(px(2.0))
        })
        .disabled_style(|d| d.opacity(0.45))
        .part(PartName("overline".into()), |s| {
            s.text_color(color("foreground_muted"))
                .text_size(px(11.0))
                .font_weight(500)
        })
        .part(PartName("headline".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(length("font_body"))
                .font_weight(500)
                .selected_style(|st| st.text_color(color("primary_foreground")))
        })
        .part(PartName("supporting".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .text_size(px(12.0))
                .font_weight(400)
        });

    Recipe {
        parts: BTreeSet::from(["overline".into(), "headline".into(), "supporting".into()]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn navigation_bar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .h(px(60.0))
        .px(px(8.0))
        .gap(px(4.0))
        .rounded(px(12.0))
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .part(PartName("item".into()), |s| {
            s.px(px(12.0))
                .py(px(6.0))
                .gap(px(4.0))
                .rounded(px(8.0))
                .bg(transparent)
                .text_color(color("foreground_secondary"))
                .text_size(px(12.0))
                .font_weight(500)
                .ripple(crate::style::RippleMode::None)
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
                .pressed(|p| p.bg(color("fill_pressed")).text_color(color("foreground")))
                .selected_style(|st| st.text_color(color("primary_foreground")).font_weight(600))
                .focus_visible(|f| {
                    f.focus_ring_color(color("focus"))
                        .focus_ring_width(px(2.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.opacity(0.45))
        })
        .part(PartName("indicator".into()), |s| {
            s.w(px(56.0))
                .h(px(28.0))
                .rounded(px(8.0))
                .bg(transparent)
                .selected_style(|st| st.bg(color("primary_subtle")))
        });

    Recipe {
        parts: BTreeSet::from(["item".into(), "indicator".into()]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn app_bar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .h(px(52.0))
        .px(px(14.0))
        .gap(px(12.0))
        .rounded(px(12.0))
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .part(PartName("title".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(px(16.0))
                .font_weight(600)
        });

    let variants = BTreeMap::from([(
        "scrolled".into(),
        StylePatch::default()
            .bg(color("surface_raised"))
            .shadow(shadow_control()),
    )]);

    Recipe {
        parts: BTreeSet::from(["title".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn search_bar_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);

    let base = StylePatch::default()
        .h(px(40.0))
        .px(px(12.0))
        .gap(px(8.0))
        .rounded(length("radius_control"))
        .bg(color("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .text_size(length("font_body"))
        .hover(|h| h.border_color(color("edge_strong")))
        .focus_visible(|f| {
            f.border_color(color("primary"))
                .focus_ring_color(color("focus"))
                .focus_ring_width(px(2.0))
                .focus_ring_offset(px(1.0))
        })
        .disabled_style(|d| d.opacity(0.55))
        .part(PartName("placeholder".into()), |s| {
            s.text_color(color("foreground_muted"))
        })
        .part(PartName("caret".into()), |s| {
            s.text_color(color("primary")).w(px(1.5))
        })
        .part(PartName("selection".into()), |s| s.bg(color("selection")))
        .part(PartName("action_button".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .rounded(px(999.0))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
        });

    Recipe {
        parts: BTreeSet::from([
            "placeholder".into(),
            "caret".into(),
            "selection".into(),
            "action_button".into(),
        ]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}

fn bottom_sheet_recipe() -> Recipe {
    let color = |name| Token::<Rgba>::new(name);

    let base = StylePatch::default()
        .p(px(20.0))
        .gap(px(12.0))
        .rounded(px(16.0))
        .bg(color("surface_raised"))
        .border(px(1.0))
        .border_solid()
        .border_color(color("edge"))
        .text_color(color("foreground"))
        .shadow(shadow_modal())
        .part(PartName("backdrop".into()), |s| s.bg(color("scrim")))
        .part(PartName("handle".into()), |s| {
            s.w(px(36.0))
                .h(px(4.0))
                .rounded(px(999.0))
                .bg(color("edge_strong"))
        })
        .part(PartName("title".into()), |s| {
            s.text_color(color("foreground"))
                .text_size(px(16.0))
                .font_weight(600)
        })
        .part(PartName("description".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .text_size(px(13.0))
                .font_weight(400)
        })
        .part(PartName("close_button".into()), |s| {
            s.text_color(color("foreground_secondary"))
                .rounded(px(8.0))
                .hover(|h| h.bg(color("fill_hover")).text_color(color("foreground")))
        });

    Recipe {
        parts: BTreeSet::from([
            "backdrop".into(),
            "handle".into(),
            "title".into(),
            "description".into(),
            "close_button".into(),
        ]),
        base,
        variants: BTreeMap::new(),
        materials: HashMap::new(),
        sizes: BTreeMap::new(),
    }
}
