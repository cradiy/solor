//! Material 3 Expressive component recipes.
use std::collections::{BTreeMap, BTreeSet};

use solor::{Rgba, px};

use solor_widgets::{
    ComponentStyles, ControlSize, FieldChrome, LabelPlacement, PartName, Recipe, RippleMode, State,
    StylePatch, StyleValue, Token, WidgetStyled, default_styles,
};

use crate::{Elevation, ROLE_PREFIX, ShapeScale, TypeRole};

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
    styles.insert("input", input_recipe(false));
    styles.insert("textarea", input_recipe(true));
    styles.insert("checkbox", checkbox_recipe());
    styles.insert("radio", radio_recipe());
    styles.insert("switch", switch_recipe());
    styles.insert("slider", slider_recipe());
    super::surfaces::apply(&mut styles);
    styles.shrink_to_fit();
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
        sizes,
    }
}

fn checkbox_recipe() -> Recipe {
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    let base = StylePatch::default()
        .gap(px(12.0))
        .py(px(4.0))
        .text_size(body.size)
        .font_weight(body.weight)
        .text_color(role("on_surface"))
        .disabled_style(|d| d.text_color(disabled_ink.clone()))
        .part(PartName("indicator".into()), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .rounded(px(2.0))
                .bg(transparent)
                .border(px(2.0))
                .border_solid()
                .border_color(role("on_surface_variant"))
                .clear_shadow()
                .state_layer_color(role("on_surface"))
                .state_layer_opacity(0.0)
                .ripple(RippleMode::Unbounded)
                .hover(|h| {
                    h.border_color(role("on_surface"))
                        .state_layer_opacity(state_number("m3_state_hover"))
                })
                .pressed(|p| p.state_layer_opacity(state_number("m3_state_pressed")))
                .focus_visible(|f| {
                    f.state_layer_opacity(state_number("m3_state_focus"))
                        .focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
                .selected_style(|st| {
                    st.bg(role("primary"))
                        .border_color(role("primary"))
                        .state_layer_color(role("primary"))
                })
                .state(State::Indeterminate, |st| {
                    st.bg(role("primary"))
                        .border_color(role("primary"))
                        .state_layer_color(role("primary"))
                })
                .disabled_style(|d| {
                    d.bg(transparent)
                        .border_color(disabled_ink.clone())
                        .clear_state_layer_color()
                        .ripple(RippleMode::None)
                })
                .state(State::Selected & State::Disabled, |st| {
                    st.bg(disabled_ink.clone())
                        .border_color(transparent)
                        .clear_state_layer_color()
                        .ripple(RippleMode::None)
                })
                .state(State::Indeterminate & State::Disabled, |st| {
                    st.bg(disabled_ink.clone())
                        .border_color(transparent)
                        .clear_state_layer_color()
                        .ripple(RippleMode::None)
                })
        })
        .part(PartName("mark".into()), |s| {
            s.w(px(12.0))
                .h(px(12.0))
                .text_color(role("on_primary"))
                .disabled_style(|d| d.text_color(role("surface")))
        })
        .part(PartName("label".into()), |s| {
            s.text_color(role("on_surface"))
                .text_size(body.size)
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        });

    let invalid = StylePatch::default()
        .part(PartName("indicator".into()), |s| {
            s.border_color(role("error"))
                .state_layer_color(role("error"))
                .selected_style(|st| st.bg(role("error")).border_color(role("error")))
                .state(State::Indeterminate, |st| {
                    st.bg(role("error")).border_color(role("error"))
                })
                .focus_visible(|f| f.focus_ring_color(role("error")))
        })
        .part(PartName("mark".into()), |s| s.text_color(role("on_error")));

    Recipe {
        parts: BTreeSet::from(["indicator".into(), "mark".into(), "label".into()]),
        base,
        variants: BTreeMap::from([("invalid".into(), invalid)]),
        sizes: BTreeMap::from([
            (
                ControlSize::Sm,
                StylePatch::default()
                    .part(PartName("indicator".into()), |s| s.w(px(16.0)).h(px(16.0)))
                    .part(PartName("mark".into()), |s| s.w(px(10.0)).h(px(10.0))),
            ),
            (
                ControlSize::Lg,
                StylePatch::default()
                    .part(PartName("indicator".into()), |s| s.w(px(22.0)).h(px(22.0)))
                    .part(PartName("mark".into()), |s| s.w(px(14.0)).h(px(14.0))),
            ),
        ]),
    }
}

fn radio_recipe() -> Recipe {
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    let base = StylePatch::default()
        .gap(px(12.0))
        .text_size(body.size)
        .font_weight(body.weight)
        .text_color(role("on_surface"))
        .part(PartName("item".into()), |s| {
            s.gap(px(12.0))
                .py(px(4.0))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(PartName("indicator".into()), |s| {
            s.w(px(20.0))
                .h(px(20.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .border(px(2.0))
                .border_solid()
                .border_color(role("on_surface_variant"))
                .clear_shadow()
                .state_layer_color(role("on_surface"))
                .state_layer_opacity(0.0)
                .ripple(RippleMode::Unbounded)
                .hover(|h| {
                    h.border_color(role("on_surface"))
                        .state_layer_opacity(state_number("m3_state_hover"))
                })
                .pressed(|p| p.state_layer_opacity(state_number("m3_state_pressed")))
                .focus_visible(|f| {
                    f.state_layer_opacity(state_number("m3_state_focus"))
                        .focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
                .selected_style(|st| {
                    st.bg(transparent)
                        .border_color(role("primary"))
                        .state_layer_color(role("primary"))
                })
                .disabled_style(|d| {
                    d.bg(transparent)
                        .border_color(disabled_ink.clone())
                        .clear_state_layer_color()
                        .ripple(RippleMode::None)
                })
                .state(State::Selected & State::Disabled, |st| {
                    st.bg(transparent)
                        .border_color(disabled_ink.clone())
                        .clear_state_layer_color()
                        .ripple(RippleMode::None)
                })
        })
        .part(PartName("dot".into()), |s| {
            s.w(px(10.0))
                .h(px(10.0))
                .rounded(ShapeScale::Full.radius())
                .bg(role("primary"))
                .disabled_style(|d| d.bg(disabled_ink.clone()))
        })
        .part(PartName("label".into()), |s| {
            s.text_color(role("on_surface"))
                .text_size(body.size)
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        });

    let invalid = StylePatch::default()
        .part(PartName("indicator".into()), |s| {
            s.border_color(role("error"))
                .state_layer_color(role("error"))
                .selected_style(|st| st.border_color(role("error")))
                .focus_visible(|f| f.focus_ring_color(role("error")))
        })
        .part(PartName("dot".into()), |s| s.bg(role("error")));

    Recipe {
        parts: BTreeSet::from([
            "item".into(),
            "indicator".into(),
            "dot".into(),
            "label".into(),
        ]),
        base,
        variants: BTreeMap::from([("invalid".into(), invalid)]),
        sizes: BTreeMap::from([
            (
                ControlSize::Sm,
                StylePatch::default()
                    .part(PartName("indicator".into()), |s| s.w(px(18.0)).h(px(18.0)))
                    .part(PartName("dot".into()), |s| s.w(px(8.0)).h(px(8.0))),
            ),
            (
                ControlSize::Lg,
                StylePatch::default()
                    .part(PartName("indicator".into()), |s| s.w(px(24.0)).h(px(24.0)))
                    .part(PartName("dot".into()), |s| s.w(px(12.0)).h(px(12.0))),
            ),
        ]),
    }
}

fn switch_recipe() -> Recipe {
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_track = StyleValue::from(role("surface_container_highest")).opacity(0.12);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    // M3 Switch: 52x32 track, thumb grows from 16dp (off) -> 24dp (on) -> 28dp (pressed).
    let base = StylePatch::default()
        .w(px(52.0))
        .h(px(32.0))
        .py(px(4.0))
        .px(px(6.0))
        .rounded(ShapeScale::Full.radius())
        .bg(role("surface_container_highest"))
        .border(px(2.0))
        .border_solid()
        .border_color(role("outline"))
        .gap(px(12.0))
        .text_size(body.size)
        .font_weight(body.weight)
        .text_color(role("on_surface"))
        .pressed(|p| p.px(px(0.0)))
        .selected_style(|s| {
            s.bg(role("primary"))
                .border(px(0.0))
                .border_color(transparent)
                .px(px(4.0))
        })
        .state(State::Selected & State::Pressed, |s| s.px(px(2.0)))
        .focus_visible(|f| {
            f.focus_ring_color(role("secondary"))
                .focus_ring_width(px(3.0))
                .focus_ring_offset(px(2.0))
        })
        .disabled_style(|d| {
            d.bg(disabled_track.clone())
                .border_color(StyleValue::from(role("on_surface")).opacity(0.12))
                .opacity(1.0)
        })
        .state(State::Selected & State::Disabled, |s| {
            s.bg(StyleValue::from(role("on_surface")).opacity(0.12))
                .border(px(0.0))
                .border_color(transparent)
        })
        .part(PartName("thumb".into()), |s| {
            s.w(px(16.0))
                .h(px(16.0))
                .rounded(ShapeScale::Full.radius())
                .bg(role("outline"))
                .text_color(role("surface_container_highest"))
                .clear_shadow()
                .hover(|h| h.bg(role("on_surface_variant")))
                .pressed(|p| p.w(px(28.0)).h(px(28.0)).bg(role("on_surface_variant")))
                .selected_style(|st| {
                    st.w(px(24.0))
                        .h(px(24.0))
                        .bg(role("on_primary"))
                        .text_color(role("on_primary_container"))
                })
                .state(State::Selected & State::Hovered, |st| {
                    st.bg(role("primary_container"))
                })
                .state(State::Selected & State::Pressed, |st| {
                    st.w(px(28.0)).h(px(28.0)).bg(role("primary_container"))
                })
                .disabled_style(|d| d.bg(disabled_ink.clone()))
                .state(State::Selected & State::Disabled, |st| {
                    st.bg(role("surface"))
                })
        })
        .part(PartName("label".into()), |s| {
            s.text_color(role("on_surface"))
                .text_size(body.size)
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        });

    let invalid = StylePatch::default()
        .border_color(role("error"))
        .selected_style(|s| s.bg(role("error")))
        .focus_visible(|f| f.focus_ring_color(role("error")));

    Recipe {
        parts: BTreeSet::from(["thumb".into(), "label".into()]),
        base,
        variants: BTreeMap::from([("invalid".into(), invalid)]),
        sizes: BTreeMap::from([
            (
                ControlSize::Sm,
                StylePatch::default().w(px(44.0)).h(px(28.0)),
            ),
            (
                ControlSize::Lg,
                StylePatch::default().w(px(60.0)).h(px(36.0)),
            ),
        ]),
    }
}

fn slider_recipe() -> Recipe {
    let disabled_track = StyleValue::from(role("on_surface")).opacity(0.12);
    let disabled_fill = StyleValue::from(role("on_surface")).opacity(0.38);

    // M3 Expressive Slider: 16dp track with 4x44dp vertical bar handle (narrows to 2dp on press).
    let base = StylePatch::default()
        .w(px(280.0))
        .h(px(44.0))
        .focus_visible(|f| {
            f.focus_ring_color(role("secondary"))
                .focus_ring_width(px(3.0))
                .focus_ring_offset(px(2.0))
        })
        .disabled_style(|d| d.opacity(1.0))
        .part(PartName("track".into()), |s| {
            s.h(px(16.0))
                .rounded(ShapeScale::Full.radius())
                .bg(role("secondary_container"))
                .disabled_style(|d| d.bg(disabled_track.clone()))
        })
        .part(PartName("fill".into()), |s| {
            s.bg(role("primary"))
                .disabled_style(|d| d.bg(disabled_fill.clone()))
        })
        .part(PartName("thumb".into()), |s| {
            s.w(px(4.0))
                .h(px(44.0))
                .rounded(ShapeScale::Full.radius())
                .bg(role("primary"))
                .border(px(0.0))
                .clear_shadow()
                .pressed(|p| p.w(px(2.0)))
                .focus_visible(|f| f.focus_ring_color(role("secondary")))
                .disabled_style(|d| d.bg(disabled_fill.clone()))
        });

    let invalid = StylePatch::default()
        .focus_visible(|f| f.focus_ring_color(role("error")))
        .part(PartName("track".into()), |s| s.bg(role("error_container")))
        .part(PartName("fill".into()), |s| s.bg(role("error")))
        .part(PartName("thumb".into()), |s| {
            s.bg(role("error"))
                .focus_visible(|f| f.focus_ring_color(role("error")))
        });

    Recipe {
        parts: BTreeSet::from(["track".into(), "fill".into(), "thumb".into()]),
        base,
        variants: BTreeMap::from([("invalid".into(), invalid)]),
        sizes: BTreeMap::from([
            (
                ControlSize::Sm,
                StylePatch::default()
                    .h(px(36.0))
                    .part(PartName("track".into()), |s| s.h(px(12.0)))
                    .part(PartName("thumb".into()), |s| s.w(px(4.0)).h(px(36.0))),
            ),
            (
                ControlSize::Lg,
                StylePatch::default()
                    .h(px(52.0))
                    .part(PartName("track".into()), |s| s.h(px(24.0)))
                    .part(PartName("thumb".into()), |s| s.w(px(4.0)).h(px(52.0))),
            ),
        ]),
    }
}

fn input_recipe(multiline: bool) -> Recipe {
    let body = TypeRole::BodyLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_bg = StyleValue::from(role("on_surface")).opacity(0.04);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    // Base follows Material 3 Filled text field: 56dp height, top-only 4dp corners,
    // surface_container_highest fill, and bottom active indicator (1dp -> 2dp primary on focus).
    let base = StylePatch::default()
        .field_chrome(FieldChrome::Filled)
        .label_placement(LabelPlacement::Floating)
        .text_size(body.size)
        .font_weight(body.weight)
        .rounded(ShapeScale::ExtraSmall.radius())
        .border(px(0.0))
        .border_solid()
        .border_color(transparent)
        .bg(role("surface_container_highest"))
        .text_color(role("on_surface"))
        .gap(px(12.0))
        .hover(|h| {
            h.bg(StyleValue::from(role("surface_container_highest")).mix(role("on_surface"), 0.08))
        })
        .focus_visible(|f| f.focus_ring_width(px(0.0)))
        .disabled_style(|d| {
            d.bg(disabled_bg.clone())
                .text_color(disabled_ink.clone())
                .opacity(1.0)
        })
        .part(PartName("label".into()), |s| {
            s.text_color(role("on_surface_variant"))
                .bg(transparent)
                .focus_visible(|f| f.text_color(role("primary")))
                .invalid_style(|inv| inv.text_color(role("error")))
                .state(State::Invalid & State::FocusVisible, |f| {
                    f.text_color(role("error"))
                })
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(PartName("placeholder".into()), |s| {
            s.text_color(role("on_surface_variant"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(PartName("caret".into()), |s| {
            s.text_color(role("primary"))
                .w(px(2.0))
                .invalid_style(|inv| inv.text_color(role("error")))
        })
        .part(PartName("selection".into()), |s| {
            s.bg(StyleValue::from(role("primary")).opacity(0.24))
        })
        .part(PartName("action_button".into()), |s| {
            s.text_color(role("on_surface_variant"))
                .rounded(ShapeScale::Full.radius())
                .hover(|h| {
                    h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.08))
                        .text_color(role("on_surface"))
                })
        })
        .part(PartName("indicator".into()), |s| {
            s.h(px(1.0))
                .bg(role("on_surface_variant"))
                .hover(|h| h.bg(role("on_surface")))
                .focus_visible(|f| f.h(px(2.0)).bg(role("primary")))
                .invalid_style(|inv| inv.bg(role("error")))
                .state(State::Invalid & State::Hovered, |h| h.bg(role("error")))
                .state(State::Invalid & State::FocusVisible, |f| {
                    f.h(px(2.0)).bg(role("error"))
                })
                .disabled_style(|d| d.h(px(1.0)).bg(disabled_ink.clone()))
        });

    let base = if multiline {
        base.w(px(320.0))
            .min_w(px(120.0))
            .px(px(16.0))
            .py(px(12.0))
            .part(PartName("resize_handle".into()), |s| {
                s.text_color(role("on_surface_variant"))
                    .hover(|h| h.text_color(role("primary")))
            })
            .part(PartName("scrollbar".into()), |s| {
                s.text_color(StyleValue::from(role("on_surface_variant")).opacity(0.45))
                    .hover(|h| {
                        h.text_color(StyleValue::from(role("on_surface_variant")).opacity(0.75))
                            .bg(StyleValue::from(role("on_surface")).opacity(0.08))
                    })
                    .pressed(|p| p.text_color(role("primary")))
            })
    } else {
        base.w(px(240.0)).min_w(px(120.0)).h(px(56.0)).px(px(16.0))
    };

    let outlined = StylePatch::default()
        .field_chrome(FieldChrome::Outlined)
        .clear_bg()
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline"))
        .hover(|h| h.clear_bg().border_color(role("on_surface")))
        .focus_visible(|f| {
            f.border(px(2.0))
                .border_color(role("primary"))
                .focus_ring_width(px(0.0))
        })
        .invalid_style(|inv| inv.border_color(role("error")))
        .state(State::Invalid & State::Hovered, |h| {
            h.clear_bg().border_color(role("error"))
        })
        .state(State::Invalid & State::FocusVisible, |f| {
            f.border(px(2.0))
                .border_color(role("error"))
                .focus_ring_width(px(0.0))
        })
        .disabled_style(|d| {
            d.clear_bg()
                .border_color(StyleValue::from(role("on_surface")).opacity(0.12))
                .text_color(disabled_ink.clone())
        })
        .part(PartName("label".into()), |s| {
            s.bg(role("surface"))
                .text_color(role("on_surface_variant"))
                .focus_visible(|f| f.text_color(role("primary")))
                .invalid_style(|inv| inv.text_color(role("error")))
                .state(State::Invalid & State::FocusVisible, |f| {
                    f.text_color(role("error"))
                })
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(PartName("indicator".into()), |s| {
            s.h(px(0.0))
                .focus_visible(|f| f.h(px(0.0)))
                .invalid_style(|inv| inv.h(px(0.0)))
                .state(State::Invalid & State::FocusVisible, |f| f.h(px(0.0)))
                .disabled_style(|d| d.h(px(0.0)))
        });

    let subtle = StylePatch::default()
        .field_chrome(FieldChrome::Outlined)
        .clear_bg()
        .border(px(0.0))
        .border_color(transparent)
        .hover(|h| h.bg(StyleValue::from(role("on_surface")).opacity(0.08)))
        .part(PartName("indicator".into()), |s| {
            s.h(px(0.0))
                .focus_visible(|f| f.h(px(0.0)))
                .invalid_style(|inv| inv.h(px(0.0)))
                .disabled_style(|d| d.h(px(0.0)))
        });

    let invalid = StylePatch::default()
        .border_color(role("error"))
        .focus_visible(|f| f.border_color(role("error")).focus_ring_width(px(0.0)))
        .part(PartName("label".into()), |s| {
            s.text_color(role("error"))
                .focus_visible(|f| f.text_color(role("error")))
        })
        .part(PartName("caret".into()), |s| s.text_color(role("error")))
        .part(PartName("indicator".into()), |s| {
            s.h(px(1.0))
                .bg(role("error"))
                .hover(|h| h.bg(role("error")))
                .focus_visible(|f| f.h(px(2.0)).bg(role("error")))
        });

    let mut parts = BTreeSet::from([
        "label".into(),
        "placeholder".into(),
        "caret".into(),
        "selection".into(),
        "action_button".into(),
        "indicator".into(),
    ]);
    if multiline {
        parts.insert("resize_handle".into());
        parts.insert("scrollbar".into());
    }

    let sizes = if multiline {
        BTreeMap::new()
    } else {
        BTreeMap::from([
            (
                ControlSize::Sm,
                StylePatch::default()
                    .h(px(40.0))
                    .px(px(12.0))
                    .text_size(px(14.0)),
            ),
            (
                ControlSize::Lg,
                StylePatch::default()
                    .h(px(64.0))
                    .px(px(16.0))
                    .text_size(px(16.0)),
            ),
        ])
    };

    Recipe {
        parts,
        base,
        variants: BTreeMap::from([
            ("filled".into(), StylePatch::default()),
            ("outlined".into(), outlined),
            ("subtle".into(), subtle),
            ("invalid".into(), invalid),
        ]),
        sizes,
    }
}
