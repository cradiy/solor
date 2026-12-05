//! Default neutral component styling recipes.
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    rc::Rc,
};

use solor::{Rgba, px, style::BoxShadow};

use crate::style::{ComponentStyles, Recipe, StylePatch, Token, WidgetStyled};

/// Builds the default [`ComponentStyles`] registry containing the neutral `"button"` recipe.
///
/// The default `"button"` recipe uses [`crate::style::MaterialMode::Plain`] and provides
/// `"secondary"`, `"primary"`, `"dashed"`, `"text"`, `"link"`, and `"destructive"` variants.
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
    styles
}
