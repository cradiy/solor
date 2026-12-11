//! Material 3 Expressive recipes for surfaces, navigation, and feedback components.
use std::collections::{BTreeMap, BTreeSet};

use solor::{Rgba, px};

use solor_widgets::{
    ComponentStyles, ControlSize, PartName, Recipe, RippleMode, State, StylePatch, StyleValue,
    Token, WidgetStyled,
};

use crate::{Elevation, ROLE_PREFIX, ShapeScale, TypeRole};

fn role(name: &str) -> Token<Rgba> {
    Token::new(format!("{ROLE_PREFIX}{name}"))
}

fn mix(base: &str, layer: &str, weight: f32) -> StyleValue<Rgba> {
    StyleValue::from(role(base)).mix(role(layer), weight)
}

fn part(name: &str) -> PartName {
    PartName(name.into())
}

/// Applies Material 3 Expressive recipes for containers, navigation, and feedback controls.
pub(super) fn apply(styles: &mut ComponentStyles) {
    adapt_button_group(
        styles
            .recipe_mut("button_group")
            .expect("button_group recipe"),
    );
    adapt_dialog(styles.recipe_mut("dialog").expect("dialog recipe"));
    adapt_menu(styles.recipe_mut("menu").expect("menu recipe"));
    adapt_popover(styles.recipe_mut("popover").expect("popover recipe"));
    adapt_drawer(styles.recipe_mut("drawer").expect("drawer recipe"));
    adapt_tabs(styles.recipe_mut("tabs").expect("tabs recipe"));
    adapt_segmented(styles.recipe_mut("segmented").expect("segmented recipe"));
    adapt_select(styles.recipe_mut("select").expect("select recipe"));
    adapt_tag(styles.recipe_mut("tag").expect("tag recipe"));
    adapt_toast(styles.recipe_mut("toast").expect("toast recipe"));
    adapt_tooltip(styles.recipe_mut("tooltip").expect("tooltip recipe"));
    adapt_progress(styles.recipe_mut("progress").expect("progress recipe"));
    adapt_progress(
        styles
            .recipe_mut("progress_ring")
            .expect("progress_ring recipe"),
    );
    adapt_badge(styles.recipe_mut("badge").expect("badge recipe"));
    adapt_alert(styles.recipe_mut("alert").expect("alert recipe"));
    adapt_navigation_rail(
        styles
            .recipe_mut("navigation_rail")
            .expect("navigation_rail recipe"),
    );
    adapt_floating_toolbar(
        styles
            .recipe_mut("floating_toolbar")
            .expect("floating_toolbar recipe"),
    );
    styles.insert("fab_menu", fab_menu_recipe());
    styles.insert("loading_indicator", loading_indicator_recipe());
    adapt_card(styles.recipe_mut("card").expect("card recipe"));
    adapt_list_item(styles.recipe_mut("list_item").expect("list_item recipe"));
    adapt_navigation_bar(
        styles
            .recipe_mut("navigation_bar")
            .expect("navigation_bar recipe"),
    );
    adapt_app_bar(styles.recipe_mut("app_bar").expect("app_bar recipe"));
    adapt_search_bar(styles.recipe_mut("search_bar").expect("search_bar recipe"));
    adapt_bottom_sheet(
        styles
            .recipe_mut("bottom_sheet")
            .expect("bottom_sheet recipe"),
    );
    adapt_calendar(styles.recipe_mut("calendar").expect("calendar recipe"));
    adapt_date_picker(
        styles
            .recipe_mut("date_picker")
            .expect("date_picker recipe"),
    );
    adapt_year_calendar(
        styles
            .recipe_mut("year_calendar")
            .expect("year_calendar recipe"),
    );
}

/// M3 Expressive Connected Button Group & Split Button: 2dp gap, full-pill outer corners,
/// 4dp inner corners morphing to 8dp on press and full-pill when selected (12dp when selected+pressed),
/// tonal secondary_container unselected segments, and primary selected segment.
fn adapt_button_group(recipe: &mut Recipe) {
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_bg = StyleValue::from(role("on_surface")).opacity(0.12);
    let disabled_fg = StyleValue::from(role("on_surface")).opacity(0.38);

    recipe.base = StylePatch::default()
        .gap(px(2.0))
        .rounded(ShapeScale::Full.radius())
        .part(part("item"), |s| {
            s.min_w(px(4.0))
                .rounded(px(4.0))
                .bg(role("secondary_container"))
                .text_color(role("on_secondary_container"))
                .border(px(0.0))
                .border_color(transparent)
                .state_layer_color(role("on_secondary_container"))
                .clear_shadow()
                .hover(|h| h.shadow(Elevation::Level1.shadows()))
                .pressed(|p| p.rounded(px(8.0)).clear_shadow())
                .selected_style(|st| {
                    st.rounded(ShapeScale::Full.radius())
                        .bg(role("primary"))
                        .text_color(role("on_primary"))
                        .state_layer_color(role("on_primary"))
                })
                .state(State::Selected & State::Hovered, |st| {
                    st.shadow(Elevation::Level1.shadows())
                })
                .state(State::Selected & State::Pressed, |st| {
                    st.rounded(px(12.0)).clear_shadow()
                })
                .disabled_style(|d| {
                    d.bg(disabled_bg.clone())
                        .text_color(disabled_fg.clone())
                        .border(px(0.0))
                        .border_color(transparent)
                        .clear_shadow()
                })
                .state(State::Selected & State::Disabled, |d| {
                    d.bg(disabled_bg.clone())
                        .text_color(disabled_fg.clone())
                        .border(px(0.0))
                        .border_color(transparent)
                        .clear_shadow()
                })
        })
        .part(part("divider"), |s| s.w(px(0.0)).bg(transparent));
}

/// M3 Dialog: 28dp ExtraLarge shape, surface_container_high, Level 3 elevation, 24dp padding.
fn adapt_dialog(recipe: &mut Recipe) {
    let title = TypeRole::HeadlineSmall.style();
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .w(px(312.0))
        .p(px(24.0))
        .gap(px(16.0))
        .rounded(ShapeScale::ExtraLarge.radius())
        .bg(role("surface_container_high"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .text_size(body.size)
        .shadow(Elevation::Level3.shadows())
        .part(part("backdrop"), |s| {
            s.bg(StyleValue::from(role("scrim")).opacity(0.32))
        })
        .part(part("surface"), |s| {
            s.p(px(24.0))
                .gap(px(16.0))
                .rounded(ShapeScale::ExtraLarge.radius())
                .bg(role("surface_container_high"))
                .border(px(0.0))
                .border_color(transparent)
                .shadow(Elevation::Level3.shadows())
        })
        .part(part("header"), |s| s.gap(px(8.0)))
        .part(part("title"), |s| {
            s.text_size(title.size)
                .font_weight(title.weight)
                .text_color(role("on_surface"))
        })
        .part(part("description"), |s| {
            s.text_size(body.size)
                .font_weight(body.weight)
                .text_color(role("on_surface_variant"))
        })
        .part(part("body"), |s| {
            s.gap(px(12.0))
                .text_size(body.size)
                .text_color(role("on_surface_variant"))
        })
        .part(part("footer"), |s| s.gap(px(8.0)).pt(px(8.0)))
        .part(part("close_button"), |s| {
            s.w(px(32.0))
                .h(px(32.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .hover(|h| {
                    h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.08))
                        .text_color(role("on_surface"))
                })
                .pressed(|p| p.bg(StyleValue::from(role("on_surface_variant")).opacity(0.10)))
                .focus_visible(|f| {
                    f.focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
        });
}

/// M3 Menu: 4dp ExtraSmall corners, surface_container, Level 2 elevation, 48dp rows.
fn adapt_menu(recipe: &mut Recipe) {
    let label = TypeRole::LabelLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    recipe.base = StylePatch::default()
        .min_w(px(200.0))
        .rounded(ShapeScale::ExtraSmall.radius())
        .bg(role("surface_container"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .shadow(Elevation::Level2.shadows())
        .part(part("popup"), |s| {
            s.min_w(px(200.0))
                .py(px(8.0))
                .px(px(0.0))
                .rounded(ShapeScale::ExtraSmall.radius())
                .bg(role("surface_container"))
                .border(px(0.0))
                .border_color(transparent)
                .shadow(Elevation::Level2.shadows())
        })
        .part(part("item"), |s| {
            s.min_h(px(48.0))
                .px(px(12.0))
                .py(px(8.0))
                .gap(px(12.0))
                .rounded(ShapeScale::None.radius())
                .bg(transparent)
                .text_color(role("on_surface"))
                .hover(|h| h.bg(mix("surface_container", "on_surface", 0.08)))
                .pressed(|p| p.bg(mix("surface_container", "on_surface", 0.10)))
                .selected_style(|st| {
                    st.bg(role("secondary_container"))
                        .text_color(role("on_secondary_container"))
                })
                .focus_visible(|f| {
                    f.bg(mix("surface_container", "on_surface", 0.10))
                        .focus_ring_color(role("secondary"))
                })
                .disabled_style(|d| d.bg(transparent).text_color(disabled_ink.clone()))
        })
        .part(part("destructive_item"), |s| {
            s.text_color(role("error"))
                .hover(|h| {
                    h.bg(mix("surface_container", "error", 0.08))
                        .text_color(role("error"))
                })
                .pressed(|p| {
                    p.bg(mix("surface_container", "error", 0.10))
                        .text_color(role("error"))
                })
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("label"), |s| {
            s.text_size(label.size)
                .font_weight(label.weight)
                .text_color(role("on_surface"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("shortcut"), |s| {
            s.text_size(px(12.0))
                .text_color(role("on_surface_variant"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("icon"), |s| {
            s.w(px(20.0))
                .h(px(20.0))
                .text_color(role("on_surface_variant"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("indicator"), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .text_color(role("primary"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("chevron"), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .text_color(role("on_surface_variant"))
        })
        .part(part("section"), |s| {
            s.px(px(12.0))
                .pt(px(8.0))
                .pb(px(4.0))
                .text_size(px(11.0))
                .font_weight(500)
                .text_color(role("on_surface_variant"))
        })
        .part(part("separator"), |s| {
            s.h(px(1.0)).py(px(8.0)).bg(role("outline_variant"))
        });
}

/// M3 Rich Popover: 12dp Medium corners, surface_container, Level 2 elevation.
fn adapt_popover(recipe: &mut Recipe) {
    let title = TypeRole::TitleSmall.style();
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .min_w(px(240.0))
        .p(px(16.0))
        .gap(px(10.0))
        .rounded(ShapeScale::Medium.radius())
        .bg(role("surface_container"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .shadow(Elevation::Level2.shadows())
        .part(part("popup"), |s| {
            s.min_w(px(240.0))
                .p(px(16.0))
                .gap(px(10.0))
                .rounded(ShapeScale::Medium.radius())
                .bg(role("surface_container"))
                .border(px(0.0))
                .border_color(transparent)
                .shadow(Elevation::Level2.shadows())
        })
        .part(part("header"), |s| s.gap(px(4.0)))
        .part(part("title"), |s| {
            s.text_size(title.size)
                .font_weight(title.weight)
                .text_color(role("on_surface_variant"))
        })
        .part(part("description"), |s| {
            s.text_size(body.size)
                .text_color(role("on_surface_variant"))
        })
        .part(part("body"), |s| {
            s.gap(px(8.0))
                .text_size(body.size)
                .text_color(role("on_surface_variant"))
        })
        .part(part("close_button"), |s| {
            s.w(px(28.0))
                .h(px(28.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .hover(|h| h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.08)))
        });
}

/// M3 Navigation Drawer / Modal Sheet: 16dp Large corners, surface_container_low, Level 1 elevation.
fn adapt_drawer(recipe: &mut Recipe) {
    let title = TypeRole::TitleLarge.style();
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .w(px(360.0))
        .h(px(320.0))
        .p(px(24.0))
        .gap(px(16.0))
        .rounded(ShapeScale::Large.radius())
        .bg(role("surface_container_low"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .shadow(Elevation::Level1.shadows())
        .part(part("backdrop"), |s| {
            s.bg(StyleValue::from(role("scrim")).opacity(0.32))
        })
        .part(part("surface"), |s| {
            s.p(px(24.0))
                .gap(px(16.0))
                .rounded(ShapeScale::Large.radius())
                .bg(role("surface_container_low"))
                .border(px(0.0))
                .border_color(transparent)
                .shadow(Elevation::Level1.shadows())
        })
        .part(part("header"), |s| s.gap(px(6.0)))
        .part(part("title"), |s| {
            s.text_size(title.size)
                .font_weight(title.weight)
                .text_color(role("on_surface"))
        })
        .part(part("description"), |s| {
            s.text_size(body.size)
                .text_color(role("on_surface_variant"))
        })
        .part(part("body"), |s| s.gap(px(12.0)))
        .part(part("footer"), |s| s.gap(px(8.0)).pt(px(8.0)))
        .part(part("close_button"), |s| {
            s.w(px(32.0))
                .h(px(32.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .hover(|h| h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.08)))
        })
        .part(part("resize_handle"), |s| {
            s.bg(role("outline_variant"))
                .hover(|h| h.bg(role("primary")))
        });
}

/// M3 Primary Tabs: 48dp height, 3dp primary indicator, outline_variant divider.
fn adapt_tabs(recipe: &mut Recipe) {
    let label = TypeRole::TitleSmall.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    recipe.base = StylePatch::default()
        .gap(px(16.0))
        .text_size(label.size)
        .text_color(role("on_surface"))
        .part(part("list"), |s| {
            s.gap(px(0.0))
                .bg(role("surface"))
                .border_color(role("outline_variant"))
        })
        .part(part("tab"), |s| {
            s.h(px(48.0))
                .px(px(16.0))
                .gap(px(8.0))
                .rounded(ShapeScale::None.radius())
                .text_size(label.size)
                .font_weight(label.weight)
                .text_color(role("on_surface_variant"))
                .bg(transparent)
                .hover(|h| {
                    h.text_color(role("on_surface"))
                        .bg(StyleValue::from(role("on_surface")).opacity(0.08))
                })
                .pressed(|p| p.bg(StyleValue::from(role("on_surface")).opacity(0.10)))
                .selected_style(|st| {
                    st.text_color(role("primary"))
                        .hover(|h| h.bg(StyleValue::from(role("primary")).opacity(0.08)))
                })
                .focus_visible(|f| {
                    f.focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.bg(transparent).text_color(disabled_ink.clone()))
        })
        .part(part("indicator"), |s| {
            s.h(px(3.0))
                .rounded(px(3.0))
                .bg(role("primary"))
                .disabled_style(|d| d.bg(disabled_ink.clone()))
        })
        .part(part("icon"), |s| {
            s.w(px(20.0))
                .h(px(20.0))
                .text_color(role("on_surface_variant"))
                .selected_style(|st| st.text_color(role("primary")))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("panel"), |s| s.p(px(16.0)));
}

/// M3 Segmented Button: 40dp full pill, 1dp outline border, secondary_container selected pill.
fn adapt_segmented(recipe: &mut Recipe) {
    let label = TypeRole::LabelLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    recipe.base = StylePatch::default()
        .w(px(300.0))
        .h(px(40.0))
        .p(px(0.0))
        .rounded(ShapeScale::Full.radius())
        .bg(transparent)
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline"))
        .disabled_style(|d| {
            d.border_color(StyleValue::from(role("on_surface")).opacity(0.12))
                .opacity(1.0)
        })
        .part(part("item"), |s| {
            s.px(px(12.0))
                .gap(px(8.0))
                .rounded(ShapeScale::Full.radius())
                .text_size(label.size)
                .font_weight(label.weight)
                .text_color(role("on_surface"))
                .hover(|h| h.bg(StyleValue::from(role("on_surface")).opacity(0.08)))
                .pressed(|p| p.bg(StyleValue::from(role("on_surface")).opacity(0.10)))
                .selected_style(|st| st.text_color(role("on_secondary_container")))
                .state(State::Selected & State::Hovered, |st| {
                    st.bg(StyleValue::from(role("on_secondary_container")).opacity(0.08))
                })
                .state(State::Selected & State::Pressed, |st| {
                    st.bg(StyleValue::from(role("on_secondary_container")).opacity(0.10))
                })
                .focus_visible(|f| {
                    f.focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("indicator"), |s| {
            s.rounded(ShapeScale::Full.radius())
                .bg(role("secondary_container"))
                .clear_shadow()
                .disabled_style(|d| d.bg(StyleValue::from(role("on_surface")).opacity(0.12)))
        })
        .part(part("icon"), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .text_color(role("on_surface"))
                .selected_style(|st| st.text_color(role("on_secondary_container")))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        });
}

/// M3 Exposed Dropdown Select: Outlined/Filled trigger + M3 surface_container Level 2 menu popup.
fn adapt_select(recipe: &mut Recipe) {
    let body = TypeRole::BodyLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    recipe.base = StylePatch::default()
        .w(px(240.0))
        .min_w(px(120.0))
        .h(px(48.0))
        .px(px(16.0))
        .gap(px(8.0))
        .rounded(ShapeScale::ExtraSmall.radius())
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline"))
        .bg(transparent)
        .text_color(role("on_surface"))
        .text_size(body.size)
        .font_weight(body.weight)
        .hover(|h| h.border_color(role("on_surface")))
        .focus_visible(|f| {
            f.border(px(2.0))
                .border_color(role("primary"))
                .focus_ring_color(role("secondary"))
        })
        .disabled_style(|d| {
            d.border_color(StyleValue::from(role("on_surface")).opacity(0.12))
                .text_color(disabled_ink.clone())
        })
        .part(part("value"), |s| {
            s.text_color(role("on_surface"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("placeholder"), |s| {
            s.text_color(role("on_surface_variant"))
        })
        .part(part("chevron"), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .text_color(role("on_surface_variant"))
        })
        .part(part("icon"), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .text_color(role("on_surface_variant"))
        })
        .part(part("popup"), |s| {
            s.py(px(8.0))
                .px(px(0.0))
                .rounded(ShapeScale::ExtraSmall.radius())
                .bg(role("surface_container"))
                .border(px(0.0))
                .border_color(transparent)
                .shadow(Elevation::Level2.shadows())
        })
        .part(part("option"), |s| {
            s.min_h(px(44.0))
                .px(px(16.0))
                .py(px(8.0))
                .gap(px(12.0))
                .rounded(ShapeScale::None.radius())
                .bg(transparent)
                .text_color(role("on_surface"))
                .hover(|h| h.bg(mix("surface_container", "on_surface", 0.08)))
                .selected_style(|st| {
                    st.bg(role("secondary_container"))
                        .text_color(role("on_secondary_container"))
                })
                .disabled_style(|d| d.bg(transparent).text_color(disabled_ink.clone()))
        })
        .part(part("option_description"), |s| {
            s.text_size(px(12.0)).text_color(role("on_surface_variant"))
        })
        .part(part("check"), |s| {
            s.w(px(18.0)).h(px(18.0)).text_color(role("primary"))
        })
        .part(part("empty"), |s| {
            s.py(px(12.0))
                .px(px(16.0))
                .text_color(role("on_surface_variant"))
        });

    recipe.variants.insert(
        "filled".into(),
        StylePatch::default()
            .bg(role("surface_container_highest"))
            .border(px(0.0))
            .border_color(transparent),
    );
    recipe.variants.insert(
        "outline".into(),
        StylePatch::default()
            .clear_bg()
            .border(px(1.0))
            .border_color(role("outline")),
    );
}

/// M3 Chip (Tag): 32dp height, 8dp Small corners, 1dp outline_variant border, LabelLarge.
fn adapt_tag(recipe: &mut Recipe) {
    let label = TypeRole::LabelLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    recipe.base = StylePatch::default()
        .h(px(32.0))
        .px(px(12.0))
        .gap(px(8.0))
        .rounded(ShapeScale::Small.radius())
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline_variant"))
        .bg(transparent)
        .text_color(role("on_surface_variant"))
        .text_size(label.size)
        .font_weight(label.weight)
        .hover(|h| h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.08)))
        .pressed(|p| p.bg(StyleValue::from(role("on_surface_variant")).opacity(0.10)))
        .selected_style(|st| {
            st.bg(role("secondary_container"))
                .border_color(transparent)
                .text_color(role("on_secondary_container"))
        })
        .focus_visible(|f| {
            f.focus_ring_color(role("secondary"))
                .focus_ring_width(px(3.0))
                .focus_ring_offset(px(2.0))
        })
        .disabled_style(|d| {
            d.border_color(StyleValue::from(role("on_surface")).opacity(0.12))
                .text_color(disabled_ink.clone())
        })
        .part(part("label"), |s| {
            s.text_size(label.size)
                .font_weight(label.weight)
                .text_color(role("on_surface_variant"))
                .selected_style(|st| st.text_color(role("on_secondary_container")))
        })
        .part(part("icon"), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .text_color(role("primary"))
                .selected_style(|st| st.text_color(role("on_secondary_container")))
        })
        .part(part("close_button"), |s| {
            s.w(px(18.0))
                .h(px(18.0))
                .rounded(ShapeScale::Full.radius())
                .text_color(role("on_surface_variant"))
                .hover(|h| h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.12)))
        });

    let filter = StylePatch::default()
        .bg(role("secondary_container"))
        .border_color(transparent)
        .text_color(role("on_secondary_container"))
        .part(part("label"), |s| {
            s.text_color(role("on_secondary_container"))
        });
    let elevated = StylePatch::default()
        .bg(role("surface_container_low"))
        .border(px(0.0))
        .border_color(transparent)
        .shadow(Elevation::Level1.shadows());
    recipe
        .variants
        .insert("assist".into(), StylePatch::default());
    recipe.variants.insert("filter".into(), filter);
    recipe
        .variants
        .insert("input".into(), StylePatch::default());
    recipe
        .variants
        .insert("suggestion".into(), StylePatch::default());
    recipe.variants.insert("elevated".into(), elevated);
}

/// M3 Snackbar (Toast): 4dp corners, inverse_surface + inverse_on_surface, Level 3 elevation.
fn adapt_toast(recipe: &mut Recipe) {
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .w(px(344.0))
        .min_h(px(48.0))
        .px(px(16.0))
        .py(px(14.0))
        .gap(px(12.0))
        .rounded(ShapeScale::ExtraSmall.radius())
        .bg(role("inverse_surface"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("inverse_on_surface"))
        .text_size(body.size)
        .font_weight(body.weight)
        .shadow(Elevation::Level3.shadows())
        .part(part("message"), |s| {
            s.text_size(body.size)
                .font_weight(body.weight)
                .text_color(role("inverse_on_surface"))
        })
        .part(part("description"), |s| {
            s.text_size(px(13.0))
                .text_color(StyleValue::from(role("inverse_on_surface")).opacity(0.85))
        })
        .part(part("icon"), |s| {
            s.w(px(20.0))
                .h(px(20.0))
                .text_color(role("inverse_primary"))
        })
        .part(part("close"), |s| {
            s.w(px(24.0))
                .h(px(24.0))
                .rounded(ShapeScale::Full.radius())
                .text_color(role("inverse_on_surface"))
                .hover(|h| h.bg(StyleValue::from(role("inverse_on_surface")).opacity(0.12)))
        });
}

/// M3 Plain Tooltip: 4dp ExtraSmall corners, inverse_surface + inverse_on_surface.
fn adapt_tooltip(recipe: &mut Recipe) {
    let body = TypeRole::BodySmall.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .px(px(8.0))
        .py(px(4.0))
        .rounded(ShapeScale::ExtraSmall.radius())
        .bg(role("inverse_surface"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("inverse_on_surface"))
        .text_size(body.size)
        .font_weight(body.weight)
        .clear_shadow()
        .part(part("shortcut"), |s| {
            s.text_size(px(11.0))
                .text_color(StyleValue::from(role("inverse_on_surface")).opacity(0.75))
        });
}

/// M3 Progress Indicator: 4dp rounded secondary_container track + primary fill.
fn adapt_progress(recipe: &mut Recipe) {
    let label = TypeRole::LabelMedium.style();

    recipe.base = StylePatch::default()
        .gap(px(10.0))
        .text_color(role("on_surface"))
        .text_size(label.size)
        .font_weight(label.weight)
        .part(part("track"), |s| {
            s.h(px(4.0))
                .rounded(ShapeScale::Full.radius())
                .bg(role("secondary_container"))
        })
        .part(part("fill"), |s| s.bg(role("primary")))
        .part(part("label"), |s| {
            s.text_color(role("on_surface_variant"))
                .text_size(label.size)
                .font_weight(label.weight)
        });
}

/// M3 Badge: error container fill + on_error label, 16dp pill height, LabelSmall.
fn adapt_badge(recipe: &mut Recipe) {
    let label = TypeRole::LabelSmall.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .min_w(px(16.0))
        .h(px(16.0))
        .px(px(4.0))
        .rounded(ShapeScale::Full.radius())
        .bg(role("error"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_error"))
        .text_size(label.size)
        .font_weight(label.weight)
        .part(part("label"), |s| {
            s.text_color(role("on_error"))
                .text_size(label.size)
                .font_weight(label.weight)
        });
}

/// M3 Banner/Card Alert: 12dp Medium corners, harmonized status container roles.
fn adapt_alert(recipe: &mut Recipe) {
    let title = TypeRole::TitleSmall.style();
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .p(px(16.0))
        .gap(px(12.0))
        .rounded(ShapeScale::Medium.radius())
        .bg(role("surface_container_high"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .text_size(body.size)
        .part(part("title"), |s| {
            s.text_size(title.size)
                .font_weight(title.weight)
                .text_color(role("on_surface"))
        })
        .part(part("description"), |s| {
            s.text_size(body.size)
                .text_color(role("on_surface_variant"))
        })
        .part(part("icon"), |s| {
            s.w(px(20.0)).h(px(20.0)).text_color(role("primary"))
        })
        .part(part("actions"), |s| s.gap(px(8.0)))
        .part(part("close_button"), |s| {
            s.w(px(28.0))
                .h(px(28.0))
                .rounded(ShapeScale::Full.radius())
                .text_color(role("on_surface_variant"))
                .hover(|h| h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.08)))
        });

    let mut variants = BTreeMap::new();
    for (name, bg_role, fg_role, icon_role) in [
        (
            "neutral",
            "surface_container_high",
            "on_surface",
            "on_surface_variant",
        ),
        ("info", "info_container", "on_info_container", "info"),
        (
            "success",
            "success_container",
            "on_success_container",
            "success",
        ),
        (
            "warning",
            "warning_container",
            "on_warning_container",
            "warning",
        ),
        ("error", "error_container", "on_error_container", "error"),
    ] {
        variants.insert(
            name.into(),
            StylePatch::default()
                .bg(role(bg_role))
                .text_color(role(fg_role))
                .part(part("title"), |s| s.text_color(role(fg_role)))
                .part(part("description"), |s| s.text_color(role(fg_role)))
                .part(part("icon"), |s| s.text_color(role(icon_role))),
        );
    }
    variants.insert(
        "solid".into(),
        StylePatch::default()
            .bg(role("inverse_surface"))
            .text_color(role("inverse_on_surface"))
            .part(part("title"), |s| s.text_color(role("inverse_on_surface")))
            .part(part("description"), |s| {
                s.text_color(role("inverse_on_surface"))
            })
            .part(part("icon"), |s| s.text_color(role("inverse_primary"))),
    );
    recipe.variants = variants;
}

/// M3 Navigation Rail: 20dp surface_container_low rail, 48dp pill destinations, secondary_container
/// active indicator, bounded ink ripple, and 3dp secondary focus ring.
fn adapt_navigation_rail(recipe: &mut Recipe) {
    let label = TypeRole::LabelLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .w(px(210.0))
        .p(px(12.0))
        .gap(px(6.0))
        .rounded(px(20.0))
        .bg(role("surface_container_low"))
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline_variant"))
        .part(part("item"), |s| {
            s.h(px(48.0))
                .px(px(16.0))
                .gap(px(12.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .text_size(label.size)
                .font_weight(500)
                .state_layer_color(role("on_surface"))
                .state_layer_opacity(0.0)
                .ripple(RippleMode::Bounded)
                .hover(|h| h.state_layer_opacity(0.08))
                .pressed(|p| p.state_layer_opacity(0.10))
                .selected_style(|st| {
                    st.bg(role("secondary_container"))
                        .text_color(role("on_secondary_container"))
                        .font_weight(600)
                        .state_layer_color(role("on_secondary_container"))
                })
                .focus_visible(|f| {
                    f.state_layer_opacity(0.08)
                        .focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.opacity(0.38).ripple(RippleMode::None))
        });
}

/// M3 Expressive Floating Toolbar: full-pill surface_container_high bar with Level 3 shadow,
/// 40dp pill actions, primary active pill, and pressed corner morphing.
fn adapt_floating_toolbar(recipe: &mut Recipe) {
    let label = TypeRole::LabelLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .p(px(6.0))
        .gap(px(4.0))
        .rounded(ShapeScale::Full.radius())
        .bg(role("surface_container_high"))
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline_variant"))
        .shadow(Elevation::Level3.shadows())
        .part(part("item"), |s| {
            s.h(px(40.0))
                .px(px(12.0))
                .gap(px(6.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .text_size(label.size)
                .font_weight(500)
                .state_layer_color(role("on_surface"))
                .state_layer_opacity(0.0)
                .ripple(RippleMode::Bounded)
                .hover(|h| h.state_layer_opacity(0.08))
                .pressed(|p| p.rounded(px(12.0)).state_layer_opacity(0.10))
                .selected_style(|st| {
                    st.bg(role("primary"))
                        .text_color(role("on_primary"))
                        .px(px(18.0))
                        .state_layer_color(role("on_primary"))
                })
                .focus_visible(|f| {
                    f.state_layer_opacity(0.08)
                        .focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.opacity(0.38).ripple(RippleMode::None))
        });
}

/// M3 Expressive FAB Menu: 56dp Large-shape trigger morphing to full circle on open, with 44dp
/// pill primary_container action items and Level 3 elevation.
fn fab_menu_recipe() -> Recipe {
    let label = TypeRole::LabelLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    let base = StylePatch::default()
        .part(part("trigger"), |s| {
            s.w(px(56.0))
                .h(px(56.0))
                .rounded(ShapeScale::Large.radius())
                .bg(role("primary"))
                .text_color(role("on_primary"))
                .shadow(Elevation::Level3.shadows())
                .state_layer_color(role("on_primary"))
                .state_layer_opacity(0.0)
                .ripple(RippleMode::Bounded)
                .hover(|h| h.state_layer_opacity(0.08))
                .pressed(|p| p.rounded(px(12.0)).state_layer_opacity(0.10))
                .selected_style(|st| st.rounded(px(28.0)))
                .focus_visible(|f| {
                    f.state_layer_opacity(0.08)
                        .focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
        })
        .part(part("item"), |s| {
            s.h(px(44.0))
                .px(px(18.0))
                .gap(px(10.0))
                .rounded(ShapeScale::Full.radius())
                .bg(role("primary_container"))
                .border(px(0.0))
                .border_color(transparent)
                .text_color(role("on_primary_container"))
                .text_size(label.size)
                .font_weight(500)
                .shadow(Elevation::Level3.shadows())
                .state_layer_color(role("on_primary_container"))
                .state_layer_opacity(0.0)
                .ripple(RippleMode::Bounded)
                .hover(|h| h.state_layer_opacity(0.08))
                .pressed(|p| p.state_layer_opacity(0.10))
        });

    Recipe {
        parts: BTreeSet::from(["trigger".into(), "item".into()]),
        base,
        variants: BTreeMap::new(),
        sizes: BTreeMap::new(),
    }
}

/// M3 Expressive Loading Indicator: primary morphing polygon inside secondary_container circle.
fn loading_indicator_recipe() -> Recipe {
    let base = StylePatch::default()
        .w(px(48.0))
        .h(px(48.0))
        .bg(role("secondary_container"))
        .text_color(role("primary"));

    Recipe {
        parts: BTreeSet::new(),
        base,
        variants: BTreeMap::new(),
        sizes: BTreeMap::new(),
    }
}

/// M3 Card: 12dp Medium shape, elevated / filled / outlined variants, bounded ink ripple.
fn adapt_card(recipe: &mut Recipe) {
    let title = TypeRole::TitleMedium.style();
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .p(px(16.0))
        .gap(px(10.0))
        .rounded(ShapeScale::Medium.radius())
        .bg(role("surface"))
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline_variant"))
        .text_color(role("on_surface"))
        .state_layer_color(role("on_surface"))
        .state_layer_opacity(0.0)
        .ripple(RippleMode::Bounded)
        .hover(|h| h.state_layer_opacity(0.08))
        .pressed(|p| p.state_layer_opacity(0.10))
        .focus_visible(|f| {
            f.state_layer_opacity(0.08)
                .focus_ring_color(role("secondary"))
                .focus_ring_width(px(3.0))
                .focus_ring_offset(px(2.0))
        })
        .part(part("title"), |s| {
            s.text_color(role("on_surface"))
                .text_size(title.size)
                .font_weight(title.weight)
        })
        .part(part("subtitle"), |s| {
            s.text_color(role("on_surface_variant"))
                .text_size(body.size)
                .font_weight(body.weight)
        });

    recipe.variants = BTreeMap::from([
        ("outlined".into(), StylePatch::default()),
        (
            "elevated".into(),
            StylePatch::default()
                .bg(role("surface_container_low"))
                .border(px(0.0))
                .border_color(transparent)
                .shadow(Elevation::Level1.shadows())
                .hover(|h| {
                    h.shadow(Elevation::Level2.shadows())
                        .state_layer_opacity(0.08)
                }),
        ),
        (
            "filled".into(),
            StylePatch::default()
                .bg(role("surface_container_highest"))
                .border(px(0.0))
                .border_color(transparent),
        ),
    ]);
}

/// M3 List Item: 56dp min height, 16dp horizontal padding, BodyLarge headline + BodyMedium
/// supporting text, secondary_container selection, bounded ripple.
fn adapt_list_item(recipe: &mut Recipe) {
    let overline = TypeRole::LabelSmall.style();
    let headline = TypeRole::BodyLarge.style();
    let supporting = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .min_h(px(56.0))
        .px(px(16.0))
        .py(px(8.0))
        .gap(px(16.0))
        .rounded(ShapeScale::Medium.radius())
        .bg(transparent)
        .text_color(role("on_surface"))
        .state_layer_color(role("on_surface"))
        .state_layer_opacity(0.0)
        .ripple(RippleMode::Bounded)
        .hover(|h| h.state_layer_opacity(0.08))
        .pressed(|p| p.state_layer_opacity(0.10))
        .selected_style(|st| {
            st.bg(role("secondary_container"))
                .text_color(role("on_secondary_container"))
                .state_layer_color(role("on_secondary_container"))
        })
        .focus_visible(|f| {
            f.state_layer_opacity(0.08)
                .focus_ring_color(role("secondary"))
                .focus_ring_width(px(3.0))
                .focus_ring_offset(px(2.0))
        })
        .disabled_style(|d| d.opacity(0.38).ripple(RippleMode::None))
        .part(part("overline"), |s| {
            s.text_color(role("on_surface_variant"))
                .text_size(overline.size)
                .font_weight(overline.weight)
        })
        .part(part("headline"), |s| {
            s.text_color(role("on_surface"))
                .text_size(headline.size)
                .font_weight(headline.weight)
                .selected_style(|st| st.text_color(role("on_secondary_container")))
        })
        .part(part("supporting"), |s| {
            s.text_color(role("on_surface_variant"))
                .text_size(supporting.size)
                .font_weight(supporting.weight)
        });
}

/// M3 Navigation Bar: 80dp surface_container bar with 64x32dp full-pill active indicator.
fn adapt_navigation_bar(recipe: &mut Recipe) {
    let label = TypeRole::LabelMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .h(px(76.0))
        .px(px(12.0))
        .gap(px(8.0))
        .rounded(ShapeScale::Large.radius())
        .bg(role("surface_container"))
        .border(px(0.0))
        .border_color(transparent)
        .part(part("item"), |s| {
            s.px(px(12.0))
                .py(px(8.0))
                .gap(px(4.0))
                .rounded(ShapeScale::Large.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .text_size(label.size)
                .font_weight(500)
                .state_layer_color(role("on_surface"))
                .state_layer_opacity(0.0)
                .ripple(RippleMode::Bounded)
                .hover(|h| h.state_layer_opacity(0.08))
                .pressed(|p| p.state_layer_opacity(0.10))
                .selected_style(|st| {
                    st.text_color(role("on_surface"))
                        .font_weight(600)
                        .state_layer_color(role("on_secondary_container"))
                })
                .focus_visible(|f| {
                    f.state_layer_opacity(0.08)
                        .focus_ring_color(role("secondary"))
                        .focus_ring_width(px(3.0))
                        .focus_ring_offset(px(2.0))
                })
                .disabled_style(|d| d.opacity(0.38).ripple(RippleMode::None))
        })
        .part(part("indicator"), |s| {
            s.w(px(64.0))
                .h(px(32.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .selected_style(|st| st.bg(role("secondary_container")))
        });
}

/// M3 Top App Bar: 64dp surface bar with TitleLarge 22px title and surface_container scrolled state.
fn adapt_app_bar(recipe: &mut Recipe) {
    let title = TypeRole::TitleLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .h(px(64.0))
        .px(px(16.0))
        .gap(px(16.0))
        .rounded(ShapeScale::Large.radius())
        .bg(role("surface"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .part(part("title"), |s| {
            s.text_color(role("on_surface"))
                .text_size(title.size)
                .font_weight(title.weight)
        });

    recipe.variants = BTreeMap::from([(
        "scrolled".into(),
        StylePatch::default()
            .bg(role("surface_container"))
            .shadow(Elevation::Level2.shadows()),
    )]);
}

/// M3 Search Bar: 56dp full-pill surface_container_high bar with BodyLarge typography.
fn adapt_search_bar(recipe: &mut Recipe) {
    let body = TypeRole::BodyLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .h(px(56.0))
        .px(px(16.0))
        .gap(px(12.0))
        .rounded(ShapeScale::Full.radius())
        .bg(role("surface_container_high"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .text_size(body.size)
        .hover(|h| h.bg(mix("surface_container_high", "on_surface", 0.06)))
        .focus_visible(|f| {
            f.focus_ring_color(role("secondary"))
                .focus_ring_width(px(3.0))
                .focus_ring_offset(px(2.0))
        })
        .disabled_style(|d| d.opacity(0.38))
        .part(part("placeholder"), |s| {
            s.text_color(role("on_surface_variant"))
        })
        .part(part("caret"), |s| s.text_color(role("primary")).w(px(2.0)))
        .part(part("selection"), |s| {
            s.bg(StyleValue::from(role("primary")).opacity(0.24))
        })
        .part(part("action_button"), |s| {
            s.text_color(role("on_surface_variant"))
                .rounded(ShapeScale::Full.radius())
                .hover(|h| {
                    h.bg(StyleValue::from(role("on_surface_variant")).opacity(0.08))
                        .text_color(role("on_surface"))
                })
        });
    recipe.parts = BTreeSet::from([
        "placeholder".into(),
        "caret".into(),
        "selection".into(),
        "action_button".into(),
    ]);
}

/// M3 Modal Bottom Sheet: 28dp ExtraLarge top corners, surface_container_low, 32x4dp drag handle.
fn adapt_bottom_sheet(recipe: &mut Recipe) {
    let title = TypeRole::TitleLarge.style();
    let body = TypeRole::BodyMedium.style();
    let transparent = Rgba::new(0, 0, 0, 0);

    recipe.base = StylePatch::default()
        .p(px(24.0))
        .gap(px(16.0))
        .rounded(ShapeScale::ExtraLarge.radius())
        .bg(role("surface_container_low"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .shadow(Elevation::Level1.shadows())
        .part(part("backdrop"), |s| {
            s.bg(StyleValue::from(role("scrim")).opacity(0.32))
        })
        .part(part("handle"), |s| {
            s.w(px(32.0))
                .h(px(4.0))
                .rounded(ShapeScale::Full.radius())
                .bg(StyleValue::from(role("on_surface_variant")).opacity(0.40))
        })
        .part(part("title"), |s| {
            s.text_color(role("on_surface"))
                .text_size(title.size)
                .font_weight(title.weight)
        })
        .part(part("description"), |s| {
            s.text_color(role("on_surface_variant"))
                .text_size(body.size)
                .font_weight(body.weight)
        })
        .part(part("close_button"), |s| {
            s.text_color(role("on_surface_variant"))
                .rounded(ShapeScale::Full.radius())
                .hover(|h| {
                    h.bg(StyleValue::from(role("on_surface")).opacity(0.08))
                        .text_color(role("on_surface"))
                })
        });
}

/// M3 Docked Calendar: 328dp container on surface_container_high, 28dp ExtraLarge corners,
/// 40dp full-circle day cells, primary selection & today ring, secondary_container range tint.
fn adapt_calendar(recipe: &mut Recipe) {
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    let root_style = StylePatch::default()
        .w(px(328.0))
        .p(px(16.0))
        .gap(px(10.0))
        .rounded(ShapeScale::ExtraLarge.radius())
        .bg(role("surface_container_high"))
        .border(px(0.0))
        .border_color(transparent)
        .text_color(role("on_surface"))
        .clear_shadow()
        .focus_visible(|f| f.focus_ring_color(role("secondary")));

    recipe.base = root_style
        .clone()
        .part(part("root"), move |_| root_style)
        .part(part("header"), |s| {
            s.gap(px(4.0)).text_color(role("on_surface_variant"))
        })
        .part(part("nav_button"), |s| {
            s.h(px(36.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .hover(|h| {
                    h.bg(mix("surface_container_high", "on_surface", 0.08))
                        .text_color(role("on_surface"))
                })
                .pressed(|p| {
                    p.bg(mix("surface_container_high", "on_surface", 0.10))
                        .text_color(role("on_surface"))
                })
                .focus_visible(|f| f.focus_ring_color(role("secondary")))
        })
        .part(part("weekday_header"), |s| {
            s.text_color(role("on_surface_variant"))
        })
        .part(part("day_cell"), |s| {
            s.h(px(40.0))
                .rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface"))
                .border_color(role("primary"))
                .hover(|h| h.bg(mix("surface_container_high", "on_surface", 0.08)))
                .selected_style(|sel| sel.bg(role("primary")).text_color(role("on_primary")))
                .indeterminate_style(|rng| {
                    rng.bg(role("secondary_container"))
                        .text_color(role("on_secondary_container"))
                })
                .disabled_style(|d| d.text_color(disabled_ink.clone()).opacity(1.0))
                .focus_visible(|f| f.focus_ring_color(role("secondary")))
        })
        .part(part("day_label"), |s| {
            s.text_color(role("on_surface_variant"))
        })
        .part(part("footer"), |s| {
            s.border_color(role("outline_variant")).gap(px(8.0))
        });

    recipe.variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .w(px(296.0))
                .bg(transparent)
                .border(px(0.0))
                .border_color(transparent)
                .rounded(px(0.0))
                .p(px(0.0))
                .clear_shadow()
                .part(part("root"), |s| {
                    s.w(px(296.0))
                        .bg(transparent)
                        .border(px(0.0))
                        .border_color(transparent)
                        .rounded(px(0.0))
                        .p(px(0.0))
                        .clear_shadow()
                }),
        ),
        (
            "compact".into(),
            StylePatch::default()
                .w(px(288.0))
                .p(px(12.0))
                .gap(px(6.0))
                .rounded(ShapeScale::Large.radius())
                .part(part("root"), |s| {
                    s.w(px(288.0))
                        .p(px(12.0))
                        .gap(px(6.0))
                        .rounded(ShapeScale::Large.radius())
                })
                .part(part("day_cell"), |s| s.h(px(36.0))),
        ),
    ]);
}

/// M3 Docked Date Picker: Outlined/Filled 48dp trigger + surface_container_high Level 3 popup.
fn adapt_date_picker(recipe: &mut Recipe) {
    let body = TypeRole::BodyLarge.style();
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);
    let disabled_border = StyleValue::from(role("on_surface")).opacity(0.12);

    let trigger_style = StylePatch::default()
        .min_w(px(120.0))
        .h(px(48.0))
        .px(px(16.0))
        .gap(px(8.0))
        .rounded(ShapeScale::ExtraSmall.radius())
        .border(px(1.0))
        .border_solid()
        .border_color(role("outline"))
        .bg(transparent)
        .text_color(role("on_surface"))
        .hover(|h| h.border_color(role("on_surface")))
        .selected_style(|sel| sel.border(px(2.0)).border_color(role("primary")))
        .focus_visible(|f| {
            f.border(px(2.0))
                .border_color(role("primary"))
                .focus_ring_color(role("secondary"))
        })
        .disabled_style(|d| {
            d.bg(transparent)
                .border_color(disabled_border.clone())
                .text_color(disabled_ink.clone())
                .opacity(1.0)
        });

    recipe.base = trigger_style
        .clone()
        .part(part("trigger"), move |_| trigger_style)
        .part(part("value"), |s| {
            s.text_size(body.size)
                .text_color(role("on_surface"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("placeholder"), |s| {
            s.text_color(role("on_surface_variant"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("icon"), |s| {
            s.text_color(role("on_surface_variant"))
                .disabled_style(|d| d.text_color(disabled_ink.clone()))
        })
        .part(part("clear_button"), |s| {
            s.rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .hover(|h| {
                    h.bg(mix("surface", "on_surface", 0.08))
                        .text_color(role("on_surface"))
                })
        })
        .part(part("popup"), |s| {
            s.p(px(16.0))
                .rounded(ShapeScale::ExtraLarge.radius())
                .border(px(0.0))
                .border_color(transparent)
                .bg(role("surface_container_high"))
                .shadow(Elevation::Level3.shadows())
        });

    let filled_trigger = StylePatch::default()
        .bg(role("surface_container_highest"))
        .border(px(0.0))
        .border_color(transparent)
        .hover(|h| {
            h.bg(mix("surface_container_highest", "on_surface", 0.08))
                .border_color(transparent)
        });
    let filled_variant = filled_trigger
        .clone()
        .part(part("trigger"), move |_| filled_trigger);

    let ghost_trigger = StylePatch::default()
        .bg(transparent)
        .border(px(0.0))
        .border_color(transparent)
        .hover(|h| {
            h.bg(mix("surface", "on_surface", 0.08))
                .border_color(transparent)
        });
    let ghost_variant = ghost_trigger
        .clone()
        .part(part("trigger"), move |_| ghost_trigger);

    recipe.variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        ("outlined".into(), StylePatch::default()),
        ("filled".into(), filled_variant.clone()),
        ("subtle".into(), filled_variant),
        ("ghost".into(), ghost_variant),
    ]);

    recipe.sizes = BTreeMap::from([
        (
            ControlSize::Sm,
            StylePatch::default()
                .h(px(40.0))
                .px(px(12.0))
                .part(part("trigger"), |s| s.h(px(40.0)).px(px(12.0))),
        ),
        (ControlSize::Md, StylePatch::default()),
        (
            ControlSize::Lg,
            StylePatch::default()
                .h(px(56.0))
                .px(px(16.0))
                .part(part("trigger"), |s| s.h(px(56.0)).px(px(16.0))),
        ),
    ]);
}

/// M3 Year Calendar: tonal surface_container_low host, surface_container 16dp month cards,
/// full-circle day cells and nav buttons, secondary_container range highlights.
fn adapt_year_calendar(recipe: &mut Recipe) {
    let transparent = Rgba::new(0, 0, 0, 0);
    let disabled_ink = StyleValue::from(role("on_surface")).opacity(0.38);

    let root_style = StylePatch::default()
        .bg(role("surface_container_low"))
        .border(px(0.0))
        .border_color(transparent)
        .rounded(ShapeScale::ExtraLarge.radius())
        .p(px(20.0))
        .gap(px(16.0))
        .text_color(role("on_surface"));

    recipe.base = root_style
        .clone()
        .part(part("root"), move |_| root_style)
        .part(part("header"), |s| {
            s.gap(px(8.0)).text_color(role("on_surface"))
        })
        .part(part("nav_button"), |s| {
            s.rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface_variant"))
                .hover(|h| {
                    h.bg(mix("surface_container_low", "on_surface", 0.08))
                        .text_color(role("on_surface"))
                })
                .pressed(|p| {
                    p.bg(mix("surface_container_low", "on_surface", 0.10))
                        .text_color(role("on_surface"))
                })
                .focus_visible(|f| f.focus_ring_color(role("secondary")))
        })
        .part(part("month_card"), |s| {
            s.rounded(ShapeScale::Large.radius())
                .border(px(0.0))
                .border_color(transparent)
                .bg(role("surface_container"))
                .p(px(12.0))
                .hover(|h| {
                    h.border_color(transparent)
                        .bg(role("surface_container_high"))
                })
        })
        .part(part("month_header"), |s| {
            s.text_color(role("on_surface"))
                .hover(|h| h.text_color(role("primary")))
                .focus_visible(|f| f.focus_ring_color(role("secondary")))
        })
        .part(part("weekday_header"), |s| {
            s.text_color(role("on_surface_variant"))
        })
        .part(part("day_cell"), |s| {
            s.rounded(ShapeScale::Full.radius())
                .bg(transparent)
                .text_color(role("on_surface"))
                .border_color(role("primary"))
                .hover(|h| h.bg(mix("surface_container", "on_surface", 0.08)))
                .selected_style(|sel| sel.bg(role("primary")).text_color(role("on_primary")))
                .indeterminate_style(|rng| {
                    rng.bg(role("secondary_container"))
                        .text_color(role("on_secondary_container"))
                })
                .disabled_style(|d| d.text_color(disabled_ink.clone()).opacity(1.0))
                .focus_visible(|f| f.focus_ring_color(role("secondary")))
        })
        .part(part("event_dot"), |s| s.bg(role("primary")));

    recipe.variants = BTreeMap::from([
        ("default".into(), StylePatch::default()),
        (
            "plain".into(),
            StylePatch::default()
                .bg(transparent)
                .border(px(0.0))
                .border_color(transparent)
                .rounded(px(0.0))
                .p(px(0.0))
                .part(part("root"), |s| {
                    s.bg(transparent)
                        .border(px(0.0))
                        .border_color(transparent)
                        .rounded(px(0.0))
                        .p(px(0.0))
                }),
        ),
    ]);
}
