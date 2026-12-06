//! Default neutral component styling recipes.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use solor::{Rgba, px, style::BoxShadow};

use crate::style::{ComponentStyles, PartName, Recipe, StylePatch, Token, WidgetStyled};

/// Builds the default [`ComponentStyles`] registry containing neutral recipes for
/// `"button"`, `"input"`, and `"textarea"`.
///
/// The `"button"` recipe uses [`crate::style::MaterialMode::Plain`] and provides
/// `"secondary"`, `"primary"`, `"dashed"`, `"text"`, `"link"`, and `"destructive"` variants.
/// The `"input"` and `"textarea"` recipes provide neutral [`crate::style::MaterialMode::Plain`]
/// defaults, `"invalid"` validation variants, and customizable sub-parts.
pub fn default_styles() -> ComponentStyles {
    let color = |name| Token::<Rgba>::new(name);
    let length = |name| Token::<solor::Pixels>::new(name);
    let transparent = Rgba::new(0, 0, 0, 0);

    let resting_shadow: Rc<[BoxShadow]> =
        Rc::from([BoxShadow::new(px(0.0), px(1.0), Rgba::new(15, 23, 42, 20)).blur(px(2.0))]);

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
        .shadow(resting_shadow)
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
        .disabled_style(|s| s.opacity(0.45));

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
    };

    let mut styles = ComponentStyles::new();
    styles.insert("button", button);
    styles.insert("input", input_recipe(false));
    styles.insert("textarea", input_recipe(true));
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

    let variants = BTreeMap::from([(
        "invalid".into(),
        StylePatch::default()
            .border_color(color("error"))
            .hover(|s| s.border_color(color("error_hover")))
            .focus_visible(|s| {
                s.border_color(color("error"))
                    .focus_ring_color(color("error").opacity(0.35))
            }),
    )]);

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
    }
}
