//! Material 3 Expressive component recipes.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use solor::{Rgba, px};

use crate::{
    design::material3::{Elevation, ROLE_PREFIX, ShapeScale, TypeRole},
    style::{
        ComponentStyles, ControlSize, PartName, Recipe, RippleMode, StylePatch, StyleValue, Token,
        WidgetStyled, default_styles,
    },
};

fn role(name: &str) -> Token<Rgba> {
    Token::new(format!("{ROLE_PREFIX}{name}"))
}

fn state_number(name: &str) -> Token<f32> {
    Token::new(name)
}

/// Complete component recipe registry for the Material 3 design pack.
///
/// Components with dedicated Material 3 recipes override the neutral defaults; remaining
/// recipes inherit the Material 3 color scheme through neutral token aliases.
pub(super) fn styles() -> ComponentStyles {
    let mut styles = default_styles();
    styles.insert("button", button_recipe());
    styles
}

fn button_recipe() -> Recipe {
    let label_large = TypeRole::LabelLarge.style();
    let disabled_container = StyleValue::from(role("on_surface")).opacity(0.12);
    let disabled_content = StyleValue::from(role("on_surface")).opacity(0.38);

    // Base follows the Material 3 Filled button (Expressive pill with pressed corner morph).
    let base = StylePatch::default()
        .h(px(40.0))
        .px(px(24.0))
        .gap(px(8.0))
        .rounded(ShapeScale::Full.radius())
        .text_size(label_large.size)
        .font_weight(label_large.weight)
        .border(px(0.0))
        .border_solid()
        .clear_shadow()
        .bg(role("primary"))
        .text_color(role("on_primary"))
        .state_layer_color(role("on_primary"))
        .state_layer_opacity(0.0)
        .ripple(RippleMode::Bounded)
        .hover(|s| {
            s.state_layer_opacity(state_number("m3_state_hover"))
                .shadow(Elevation::Level1.shadows())
        })
        .focus_visible(|s| {
            s.state_layer_opacity(state_number("m3_state_focus"))
                .focus_ring_color(role("secondary"))
                .focus_ring_width(px(3.0))
                .focus_ring_offset(px(2.0))
        })
        .pressed(|s| {
            s.state_layer_opacity(state_number("m3_state_pressed"))
                .rounded(ShapeScale::Small.radius())
                .clear_shadow()
                .scale(1.0)
        })
        .selected_style(|s| {
            s.rounded(ShapeScale::Medium.radius())
                .bg(role("secondary_container"))
                .text_color(role("on_secondary_container"))
                .state_layer_color(role("on_secondary_container"))
        })
        .disabled_style(|s| {
            s.bg(disabled_container.clone())
                .text_color(disabled_content.clone())
                .clear_state_layer_color()
                .ripple(RippleMode::None)
                .clear_shadow()
        })
        .part(PartName("icon".into()), |s| s.w(px(18.0)).h(px(18.0)));

    let tonal = StylePatch::default()
        .bg(role("secondary_container"))
        .text_color(role("on_secondary_container"))
        .state_layer_color(role("on_secondary_container"));

    let elevated = StylePatch::default()
        .bg(role("surface_container_low"))
        .text_color(role("primary"))
        .state_layer_color(role("primary"))
        .shadow(Elevation::Level1.shadows())
        .hover(|s| {
            s.state_layer_opacity(state_number("m3_state_hover"))
                .shadow(Elevation::Level2.shadows())
        })
        .pressed(|s| {
            s.state_layer_opacity(state_number("m3_state_pressed"))
                .rounded(ShapeScale::Small.radius())
                .shadow(Elevation::Level1.shadows())
        });

    let outlined = StylePatch::default()
        .clear_bg()
        .clear_shadow()
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline_variant"))
        .text_color(role("primary"))
        .state_layer_color(role("primary"))
        .hover(|s| {
            s.state_layer_opacity(state_number("m3_state_hover"))
                .clear_shadow()
        })
        .disabled_style(|s| {
            s.clear_bg()
                .border_color(disabled_container.clone())
                .text_color(disabled_content.clone())
        });

    let dashed = outlined
        .clone()
        .border_dashed()
        .border_color(role("outline"));

    let text = StylePatch::default()
        .clear_bg()
        .clear_shadow()
        .border(px(0.0))
        .px(px(12.0))
        .text_color(role("primary"))
        .state_layer_color(role("primary"))
        .hover(|s| {
            s.state_layer_opacity(state_number("m3_state_hover"))
                .clear_shadow()
        })
        .disabled_style(|s| s.clear_bg().text_color(disabled_content.clone()));

    let destructive = StylePatch::default()
        .bg(role("error"))
        .text_color(role("on_error"))
        .state_layer_color(role("on_error"));

    let fab = StylePatch::default()
        .h(px(56.0))
        .min_w(px(56.0))
        .px(px(16.0))
        .rounded(ShapeScale::Large.radius())
        .bg(role("primary_container"))
        .text_color(role("on_primary_container"))
        .state_layer_color(role("on_primary_container"))
        .shadow(Elevation::Level3.shadows())
        .hover(|s| {
            s.state_layer_opacity(state_number("m3_state_hover"))
                .shadow(Elevation::Level4.shadows())
        })
        .pressed(|s| {
            s.state_layer_opacity(state_number("m3_state_pressed"))
                .rounded(ShapeScale::Medium.radius())
                .shadow(Elevation::Level3.shadows())
        })
        .part(PartName("icon".into()), |s| s.w(px(24.0)).h(px(24.0)));

    let icon_button = StylePatch::default()
        .w(px(40.0))
        .h(px(40.0))
        .p(px(0.0))
        .clear_bg()
        .clear_shadow()
        .rounded(ShapeScale::Full.radius())
        .text_color(role("on_surface_variant"))
        .state_layer_color(role("on_surface_variant"))
        .ripple(RippleMode::Unbounded)
        .hover(|s| {
            s.state_layer_opacity(state_number("m3_state_hover"))
                .clear_shadow()
        })
        .disabled_style(|s| s.clear_bg().text_color(disabled_content));

    let variants = BTreeMap::from([
        ("filled".into(), StylePatch::default()),
        ("primary".into(), StylePatch::default()),
        ("tonal".into(), tonal),
        ("elevated".into(), elevated),
        ("outlined".into(), outlined.clone()),
        ("secondary".into(), outlined),
        ("dashed".into(), dashed),
        ("text".into(), text.clone()),
        ("link".into(), text),
        ("destructive".into(), destructive),
        ("fab".into(), fab),
        ("icon".into(), icon_button),
    ]);

    // Material 3 Expressive button sizes: Sm = XS (32dp), Md = S (40dp base), Lg = M (56dp).
    let sizes = BTreeMap::from([
        (
            ControlSize::Sm,
            StylePatch::default()
                .h(px(32.0))
                .px(px(12.0))
                .gap(px(4.0))
                .text_size(px(14.0)),
        ),
        (
            ControlSize::Lg,
            StylePatch::default()
                .h(px(56.0))
                .px(px(24.0))
                .gap(px(8.0))
                .text_size(px(16.0)),
        ),
    ]);

    Recipe {
        parts: BTreeSet::from(["label".into(), "icon".into()]),
        base,
        variants,
        materials: HashMap::new(),
        sizes,
    }
}
