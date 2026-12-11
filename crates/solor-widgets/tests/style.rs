//! Unit and integration tests for `solor-widgets` theme tokens, style patches, and recipes.
use std::collections::{BTreeMap, BTreeSet};

use solor::{Pixels, Rgba, px, rgb, style::BoxShadow};
use solor_widgets::{
    Button, ButtonPart, ModeValues, Part, Recipe, ResolveContext, State, StateSelector,
    StyleGradient, StylePatch, StyleSet, StyleShadow, StyleValue, Theme, ThemeScope, ThemeStore,
    Token, TokenDefinition, WidgetStyled, default_styles, default_theme,
    style::{Resolved, resolve_style},
};

fn test_theme() -> Theme {
    Theme {
        modes: BTreeSet::from(["a".into(), "b".into()]),
        style_sets: BTreeMap::from([(
            "base".into(),
            StyleSet {
                extends: None,
                tokens: BTreeMap::from([
                    (
                        "measure".into(),
                        TokenDefinition::Length(ModeValues::constant(px(7.0)).mode("b", px(19.0))),
                    ),
                    (
                        "pigment".into(),
                        TokenDefinition::Color(
                            ModeValues::constant(rgb(0x193b71)).mode("b", rgb(0xd8b864)),
                        ),
                    ),
                    (
                        "coefficient".into(),
                        TokenDefinition::Number(ModeValues::constant(0.7)),
                    ),
                ]),
            },
        )]),
    }
}

#[test]
fn token_expressions_preserve_mode_dependencies_and_fixed_literals() {
    let theme = test_theme();
    let patch = StylePatch::default()
        .w(Token::<Pixels>::new("measure").scale(2.0))
        .h(px(31.0))
        .bg(Token::<Rgba>::new("pigment").opacity(0.4));

    let first = resolve_style(
        &[&patch],
        &ResolveContext::new(&theme, "a", "base").unwrap(),
        &StateSelector::default(),
        None,
    )
    .unwrap();
    let second = resolve_style(
        &[&patch],
        &ResolveContext::new(&theme, "b", "base").unwrap(),
        &StateSelector::default(),
        None,
    )
    .unwrap();

    assert_eq!(first.width, Resolved::Value(px(14.0)));
    assert_eq!(second.width, Resolved::Value(px(38.0)));
    assert_eq!(first.height, second.height);
    assert_ne!(first.background, second.background);
    let Resolved::Value(color) = second.background else {
        panic!("expected resolved background color");
    };
    assert_eq!(color.alpha, 102);
}

#[test]
fn instance_base_and_clear_override_lower_layer_states() {
    let theme = test_theme();
    let context = ResolveContext::new(&theme, "a", "base").unwrap();
    let recipe = Recipe {
        base: StylePatch::default()
            .w(px(21.0))
            .bg(rgb(0x845129))
            .hover(|s| s.w(px(42.0)).bg(rgb(0x294584))),
        ..Default::default()
    };
    let instance = StylePatch::default().w(px(13.0)).clear_bg();

    let overridden = recipe
        .resolve(None, &[], &instance, &context, &State::Hovered.into(), None)
        .unwrap();
    assert_eq!(overridden.width, Resolved::Value(px(13.0)));
    assert_eq!(overridden.background, Resolved::Clear);

    let inherited = recipe
        .resolve(
            None,
            &[],
            &StylePatch::default(),
            &context,
            &State::Hovered.into(),
            None,
        )
        .unwrap();
    assert_eq!(inherited.width, Resolved::Value(px(42.0)));
    assert!(matches!(inherited.background, Resolved::Value(_)));
}

#[derive(Clone, Copy)]
enum SegmentPart {
    Marker,
}

impl Part for SegmentPart {
    fn name(&self) -> &str {
        "marker"
    }
}

#[derive(Default)]
struct ProbeElement {
    style: StylePatch,
}

impl WidgetStyled for ProbeElement {
    type Part = SegmentPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

#[test]
fn component_parts_merge_without_leaking_layout_and_match_combined_states() {
    let theme = test_theme();
    let context = ResolveContext::new(&theme, "a", "base").unwrap();
    let element = ProbeElement::default()
        .w(px(200.0))
        .part(SegmentPart::Marker, |s| s.w(px(9.0)))
        .part(SegmentPart::Marker, |s| {
            s.bg(rgb(0x982375))
                .state(State::Selected & State::Hovered, |s| s.w(px(17.0)))
        });

    element.style.validate(&context, &["marker"]).unwrap();
    assert!(element.style.validate(&context, &["caption"]).is_err());

    let marker = resolve_style(
        &[&element.style],
        &context,
        &(State::Selected & State::Hovered),
        Some("marker"),
    )
    .unwrap();
    assert_eq!(marker.width, Resolved::Value(px(17.0)));
    assert!(matches!(marker.background, Resolved::Value(_)));

    let selected_only = resolve_style(
        &[&element.style],
        &context,
        &State::Selected.into(),
        Some("marker"),
    )
    .unwrap();
    assert_eq!(selected_only.width, Resolved::Value(px(9.0)));

    let root = resolve_style(&[&element.style], &context, &StateSelector::default(), None).unwrap();
    assert_eq!(root.width, Resolved::Value(px(200.0)));
    assert_eq!(root.background, Resolved::Unset);
}

#[test]
fn inherited_aliases_follow_child_and_scope_while_qualified_tokens_bypass_scopes() {
    let mut theme = test_theme();
    theme.style_sets.get_mut("base").unwrap().tokens.insert(
        "alias".into(),
        TokenDefinition::Length(ModeValues::constant(Token::<Pixels>::new("measure"))),
    );
    theme.style_sets.insert(
        "child".into(),
        StyleSet {
            extends: Some("base".into()),
            tokens: BTreeMap::from([(
                "measure".into(),
                TokenDefinition::Length(ModeValues::constant(px(23.0))),
            )]),
        },
    );
    theme.validate().unwrap();

    let scope = ThemeScope::with_style_set("child").length("measure", px(29.0));
    let context = ResolveContext::new(&theme, "a", "base")
        .unwrap()
        .scoped(&scope)
        .unwrap();

    assert_eq!(
        StyleValue::from(Token::<Pixels>::new("alias"))
            .resolve(&context)
            .unwrap(),
        px(29.0)
    );
    assert_eq!(
        StyleValue::from(Token::<Pixels>::new("alias").in_style_set("base"))
            .resolve(&context)
            .unwrap(),
        px(7.0)
    );
}

#[test]
fn mode_fallback_walks_outer_scopes_and_parent_style_sets() {
    let mut theme = test_theme();
    theme.style_sets.insert(
        "child".into(),
        StyleSet::new()
            .extends("base")
            .length("measure", ModeValues::empty().mode("b", px(41.0))),
    );
    theme.validate().unwrap();

    let outer = ThemeScope::new().length("measure", px(15.0));
    let inner = ThemeScope::new().length_modes("measure", ModeValues::empty().mode("b", px(55.0)));

    // Mode "b" resolves from inner scope.
    let ctx_b = ResolveContext::new(&theme, "b", "child")
        .unwrap()
        .scoped(&outer)
        .unwrap()
        .scoped(&inner)
        .unwrap();
    assert_eq!(
        StyleValue::from(Token::<Pixels>::new("measure"))
            .resolve(&ctx_b)
            .unwrap(),
        px(55.0)
    );

    // Mode "a" has no value in inner scope, so lookup continues to outer scope.
    let ctx_a = ResolveContext::new(&theme, "a", "child")
        .unwrap()
        .scoped(&outer)
        .unwrap()
        .scoped(&inner)
        .unwrap();
    assert_eq!(
        StyleValue::from(Token::<Pixels>::new("measure"))
            .resolve(&ctx_a)
            .unwrap(),
        px(15.0)
    );

    // Without outer scope, mode "a" skips child's mode-"b"-only definition and falls back to parent "base".
    let ctx_parent = ResolveContext::new(&theme, "a", "child").unwrap();
    assert_eq!(
        StyleValue::from(Token::<Pixels>::new("measure"))
            .resolve(&ctx_parent)
            .unwrap(),
        px(7.0)
    );
}

#[test]
fn theme_store_replace_is_atomic_and_noop_updates_keep_revision() {
    let mut store = ThemeStore::new(test_theme(), "a").unwrap();
    let before = store.theme().clone();

    let mut cyclic = before.clone();
    cyclic.style_sets.get_mut("base").unwrap().tokens.insert(
        "loop".into(),
        TokenDefinition::Number(ModeValues::constant(Token::<f32>::new("loop"))),
    );
    assert!(store.replace(cyclic).is_err());
    assert_eq!(store.theme(), &before);
    assert_eq!(store.revision(), 0);

    let mut missing_mode = before.clone();
    missing_mode.modes.remove("a");
    assert!(store.replace(missing_mode).is_err());
    assert_eq!(store.revision(), 0);

    assert!(store.set_mode("b").unwrap());
    assert!(!store.set_mode("b").unwrap());
    assert_eq!(store.revision(), 1);
    assert!(store.set_mode("missing").is_err());
    assert_eq!(store.mode(), "b");

    store.replace(before).unwrap();
    assert_eq!(store.revision(), 2);
}

#[test]
fn invalid_references_types_cycles_and_inactive_branches_are_rejected() {
    let theme = test_theme();
    let context = ResolveContext::new(&theme, "a", "base").unwrap();

    assert!(
        StyleValue::from(Token::<Pixels>::new("pigment"))
            .resolve(&context)
            .unwrap_err()
            .to_string()
            .contains("type mismatch")
    );
    assert!(
        StyleValue::from(Token::<Rgba>::new("absent"))
            .resolve(&context)
            .unwrap_err()
            .to_string()
            .contains("unknown token")
    );

    let inactive_bad_hover = StylePatch::default().hover(|s| s.opacity(1.5));
    assert!(inactive_bad_hover.validate(&context, &[]).is_err());

    let negative_length = StylePatch::default().w(px(-4.0));
    assert!(negative_length.validate(&context, &[]).is_err());

    let empty_selector = StylePatch::default().state(StateSelector::default(), |s| s.opacity(0.5));
    assert!(empty_selector.validate(&context, &[]).is_err());

    let bad_gradient = StylePatch::default().bg_gradient(StyleGradient::linear(
        90.0,
        [(0.8, rgb(0xffffff).into()), (0.2, rgb(0x000000).into())],
    ));
    assert!(bad_gradient.validate(&context, &[]).is_err());

    let mut inheritance_cycle = test_theme();
    inheritance_cycle
        .style_sets
        .get_mut("base")
        .unwrap()
        .extends = Some("base".into());
    assert!(inheritance_cycle.validate().is_err());
}

#[test]
fn default_theme_and_default_button_recipe_validate_across_all_modes_and_variants() {
    let theme = default_theme();
    theme.validate().unwrap();

    let styles = default_styles();
    styles.validate(&theme).unwrap();

    for mode in ["light", "dark"] {
        let context = ResolveContext::new(&theme, mode, "neutral").unwrap();
        let recipe = styles.recipe("button").unwrap();
        for variant in [
            None,
            Some("secondary"),
            Some("primary"),
            Some("dashed"),
            Some("text"),
            Some("link"),
            Some("destructive"),
        ] {
            let root = recipe
                .resolve(
                    variant,
                    &[],
                    &StylePatch::default(),
                    &context,
                    &StateSelector::default(),
                    None,
                )
                .unwrap();
            assert!(matches!(root.font_size, Resolved::Value(_)));
        }
        assert!(
            recipe
                .resolve(
                    Some("unknown"),
                    &[],
                    &StylePatch::default(),
                    &context,
                    &StateSelector::default(),
                    None
                )
                .is_err()
        );
    }

    // Verify Button::validate catches unknown variants and unknown parts on Button instances.
    let context = ResolveContext::new(&theme, "light", "neutral").unwrap();
    let valid_btn = Button::new("OK")
        .variant("primary")
        .part(ButtonPart::Label, |s| s.font_weight(700));
    valid_btn.validate(&context, &styles).unwrap();

    let bad_variant_btn = Button::new("Bad").variant("nonexistent");
    assert!(bad_variant_btn.validate(&context, &styles).is_err());

    // Verify `ComputedStyle::changes_from` separates paint-only from layout changes.
    let prev = styles
        .recipe("button")
        .unwrap()
        .resolve(
            Some("primary"),
            &[],
            &StylePatch::default(),
            &context,
            &StateSelector::default(),
            None,
        )
        .unwrap();
    let paint_only = styles
        .recipe("button")
        .unwrap()
        .resolve(
            Some("primary"),
            &[],
            &StylePatch::default(),
            &context,
            &State::Hovered.into(),
            None,
        )
        .unwrap();
    let changes = paint_only.changes_from(&prev);
    assert!(!changes.layout);
    assert!(changes.paint);
}

#[test]
fn style_patch_is_empty_and_resolve_layers_matches_resolve() {
    use solor_widgets::style::{Declarations, PartName};

    assert!(Declarations::default().is_empty());
    assert!(StylePatch::default().is_empty());

    let non_empty_prop = StylePatch::default().w(px(12.0));
    assert!(!non_empty_prop.is_empty());
    let non_empty_state = StylePatch::default().hover(|s| s.opacity(0.8));
    assert!(!non_empty_state.is_empty());
    let non_empty_part =
        StylePatch::default().part(PartName("label".into()), |s| s.font_weight(600));
    assert!(!non_empty_part.is_empty());

    let theme = default_theme();
    let styles = default_styles();
    let context = ResolveContext::new(&theme, "light", "neutral").unwrap();
    let button_recipe = styles.recipe("button").unwrap();

    let empty = StylePatch::default();
    let extra = StylePatch::default().h(px(36.0)).px(px(14.0));
    let instance = StylePatch::default()
        .hover(|s| s.bg(Token::new("fill_hover")))
        .part(PartName("label".into()), |s| s.font_weight(700));

    for variant in [None, Some("primary"), Some("text")] {
        for sel in [StateSelector::default(), State::Hovered.into()] {
            for part in [None, Some("label"), Some("icon")] {
                let via_resolve = button_recipe
                    .resolve(variant, &[&extra], &instance, &context, &sel, part)
                    .unwrap();
                let via_layers = button_recipe
                    .resolve_layers(
                        variant,
                        &[&empty, &extra, &instance, &empty],
                        &context,
                        &sel,
                        part,
                    )
                    .unwrap();
                assert_eq!(via_resolve, via_layers);
            }
        }
    }
}

#[test]
fn deep_shared_token_expressions_resolve_per_scope_and_report_cycles() {
    let mut theme = test_theme();
    let tokens = &mut theme.style_sets.get_mut("base").unwrap().tokens;
    let mut name = String::from("coefficient");
    for i in 0..128 {
        let previous = Token::<f32>::new(&name);
        let expression = StyleValue::from(previous.clone()).mix(previous, 0.5);
        name = format!("level_{i}");
        tokens.insert(
            name.clone(),
            TokenDefinition::Number(ModeValues::constant(expression)),
        );
    }

    let root = Token::<f32>::new(&name);
    let scope = ThemeScope::default().number("coefficient", 0.3);
    theme.validate().unwrap();
    let context = ResolveContext::new(&theme, "a", "base")
        .unwrap()
        .scoped(&scope)
        .unwrap();
    let mix = StyleValue::from(root.clone().in_style_set("base")).mix(root.clone(), 0.5);
    assert_eq!(mix.resolve(&context).unwrap(), 0.5);

    theme.style_sets.get_mut("base").unwrap().tokens.insert(
        "coefficient".into(),
        TokenDefinition::Number(ModeValues::constant(root.clone())),
    );
    let context = ResolveContext::new(&theme, "a", "base").unwrap();
    let error = StyleValue::from(root).resolve(&context).unwrap_err();
    assert_eq!(error.path, format!("base.{name}.a@scope"));
    assert!(error.message.contains("base.coefficient.a@scope"));
    assert!(error.message.contains("token reference cycle"));
}

#[test]
fn resolve_context_deep_inheritance_and_cycle_errors() {
    let mut theme = test_theme();
    // Chain 18 style sets (> STACK_VISITED = 16) to exercise the overflow visited-set path.
    let mut prev = "base".to_string();
    for i in 0..18 {
        let name = format!("layer_{i}");
        let mut tokens = BTreeMap::new();
        if i == 0 {
            tokens.insert(
                "deep_color".into(),
                TokenDefinition::Color(ModeValues::constant(rgb(0x123456))),
            );
        }
        theme.style_sets.insert(
            name.clone(),
            StyleSet {
                extends: Some(prev),
                tokens,
            },
        );
        prev = name;
    }
    theme.validate().unwrap();

    let ctx = ResolveContext::new(&theme, "a", &prev).unwrap();
    let resolved = StyleValue::from(Token::<Rgba>::new("deep_color"))
        .resolve(&ctx)
        .unwrap();
    assert_eq!(resolved, rgb(0x123456));

    // Reference cycle in tokens must still be detected without String stack allocations.
    let mut cyclic_theme = test_theme();
    let base_tokens = &mut cyclic_theme.style_sets.get_mut("base").unwrap().tokens;
    base_tokens.insert(
        "cycle_a".into(),
        TokenDefinition::Number(ModeValues::constant(Token::<f32>::new("cycle_b"))),
    );
    base_tokens.insert(
        "cycle_b".into(),
        TokenDefinition::Number(ModeValues::constant(Token::<f32>::new("cycle_a"))),
    );
    let cyc_ctx = ResolveContext::new(&cyclic_theme, "a", "base").unwrap();
    let err = StyleValue::from(Token::<f32>::new("cycle_a"))
        .resolve(&cyc_ctx)
        .unwrap_err();
    assert!(err.to_string().contains("token reference cycle"), "{err}");
}

#[test]
fn symbolic_shadows_adapt_across_modes_validate_errors_and_preserve_literal_compat() {
    let theme = default_theme();
    let light_ctx = ResolveContext::new(&theme, "light", "neutral").unwrap();
    let dark_ctx = ResolveContext::new(&theme, "dark", "neutral").unwrap();
    let empty_states = StateSelector::default();
    let disabled_states = State::Disabled.into();

    // 1. Symbolic StyleShadow resolves to distinct light/dark theme colors.
    let symbolic = StylePatch::default().shadow([StyleShadow::new(
        px(0.0),
        px(4.0),
        Token::<Rgba>::new("shadow"),
    )
    .blur(px(12.0))]);
    symbolic.validate(&light_ctx, &[]).unwrap();
    let light_resolved = resolve_style(&[&symbolic], &light_ctx, &empty_states, None).unwrap();
    let dark_resolved = resolve_style(&[&symbolic], &dark_ctx, &empty_states, None).unwrap();
    let light_shadows = light_resolved.shadows.value().expect("light shadow");
    let dark_shadows = dark_resolved.shadows.value().expect("dark shadow");
    assert_eq!(light_shadows.len(), 1);
    assert!(dark_shadows[0].color.alpha > light_shadows[0].color.alpha);

    // 2. Concrete BoxShadow preserves literal colors unchanged across modes.
    let literal = StylePatch::default()
        .shadow([BoxShadow::new(px(0.0), px(2.0), rgb(0x112233)).blur(px(4.0))]);
    let lit_light = resolve_style(&[&literal], &light_ctx, &empty_states, None).unwrap();
    let lit_dark = resolve_style(&[&literal], &dark_ctx, &empty_states, None).unwrap();
    assert_eq!(lit_light.shadows, lit_dark.shadows);

    // 3. Invalid StyleShadow bounds or unknown tokens fail patch validation.
    let neg_blur = StylePatch::default().shadow([StyleShadow::new(
        px(0.0),
        px(2.0),
        Token::<Rgba>::new("shadow"),
    )
    .blur(px(-1.0))]);
    assert!(neg_blur.validate(&light_ctx, &[]).is_err());

    let nan_offset = StylePatch::default().shadow([StyleShadow::new(
        px(f32::NAN),
        px(2.0),
        Token::<Rgba>::new("shadow"),
    )]);
    assert!(nan_offset.validate(&light_ctx, &[]).is_err());

    let missing_token = StylePatch::default().shadow([StyleShadow::new(
        px(0.0),
        px(2.0),
        Token::<Rgba>::new("missing_shadow_token"),
    )]);
    assert!(missing_token.validate(&light_ctx, &[]).is_err());

    // 4. Default recipes adapt shadows and scrims across light and dark modes, and clear on disabled.
    let styles = default_styles();
    let instance = StylePatch::default();
    for (component, part) in [
        ("button", None),
        ("dialog", Some("surface")),
        ("drawer", Some("surface")),
        ("popover", Some("popup")),
        ("select", Some("popup")),
        ("menu", Some("popup")),
        ("toast", None),
        ("tooltip", None),
        ("slider", Some("thumb")),
        ("segmented", Some("indicator")),
    ] {
        let recipe = styles.recipes.get(component).expect("component recipe");
        let l = recipe
            .resolve(None, &[], &instance, &light_ctx, &empty_states, part)
            .unwrap();
        let d = recipe
            .resolve(None, &[], &instance, &dark_ctx, &empty_states, part)
            .unwrap();
        let ls = l.shadows.value().expect("light default shadow");
        let ds = d.shadows.value().expect("dark default shadow");
        assert!(!ls.is_empty(), "{component}.{part:?} should have shadows");
        assert!(
            ds[0].color.alpha > ls[0].color.alpha,
            "{component}.{part:?} dark shadow should be stronger than light"
        );
    }

    for overlay in ["dialog", "drawer"] {
        let recipe = styles.recipes.get(overlay).expect("overlay recipe");
        let l = recipe
            .resolve(
                None,
                &[],
                &instance,
                &light_ctx,
                &empty_states,
                Some("backdrop"),
            )
            .unwrap();
        let d = recipe
            .resolve(
                None,
                &[],
                &instance,
                &dark_ctx,
                &empty_states,
                Some("backdrop"),
            )
            .unwrap();
        let lc = *l.background.value().expect("light scrim");
        let dc = *d.background.value().expect("dark scrim");
        assert!(dc.alpha > lc.alpha, "{overlay} dark scrim should be darker");
    }

    for (component, part) in [
        ("button", None),
        ("slider", Some("thumb")),
        ("segmented", Some("indicator")),
    ] {
        let recipe = styles.recipes.get(component).expect("component recipe");
        let disabled = recipe
            .resolve(None, &[], &instance, &light_ctx, &disabled_states, part)
            .unwrap();
        assert_eq!(
            disabled.shadows,
            Resolved::Clear,
            "{component}.{part:?} should clear shadow when disabled"
        );
    }
}

#[test]
fn sparse_style_patch_preserves_canonical_equality_gradient_exclusivity_and_shrink() {
    use solor_widgets::{
        BuiltinIcon, IconSource, WidgetIcons,
        style::{PartName, StyleGradient},
    };

    // Order-independent canonical equality on sparse declarations and parts.
    let a = StylePatch::default()
        .w(px(40.0))
        .bg(Token::from_static("surface"))
        .part(PartName("label".into()), |p| p.font_weight(600))
        .part(PartName("icon".into()), |p| p.w(px(16.0)));
    let b = StylePatch::default()
        .bg(Token::new("surface"))
        .w(px(40.0))
        .part(PartName("icon".into()), |p| p.w(px(16.0)))
        .part(PartName("label".into()), |p| p.font_weight(600));
    assert_eq!(a, b);

    // Gradient <-> solid fill mutual exclusivity across declaration edits and layer resolution.
    let theme = default_theme();
    let ctx = ResolveContext::new(&theme, "light", "neutral").unwrap();
    let grad = StyleGradient::linear(
        90.0,
        [
            (0.0, StyleValue::from(Token::from_static("primary"))),
            (1.0, StyleValue::from(Token::from_static("surface"))),
        ],
    );
    let grad_layer = StylePatch::default().bg_gradient(grad.clone());
    let clear_layer = StylePatch::default().clear_bg();
    let solid_after_grad = StylePatch::default().bg_gradient(grad).bg(rgb(0x112233));

    let cleared = resolve_style(
        &[&grad_layer, &clear_layer],
        &ctx,
        &StateSelector::default(),
        None,
    )
    .unwrap();
    assert_eq!(cleared.background, Resolved::Clear);
    assert!(cleared.background_gradient.is_none());

    let solid = resolve_style(&[&solid_after_grad], &ctx, &StateSelector::default(), None).unwrap();
    assert_eq!(solid.background, Resolved::Value(rgb(0x112233)));
    assert!(solid.background_gradient.is_none());

    // Empty part edits prune back to empty and remain equal to StylePatch::EMPTY.
    let mut pruned = StylePatch::default().part(PartName("label".into()), |p| p);
    assert!(pruned.is_empty());
    assert_eq!(pruned, StylePatch::EMPTY);
    pruned.shrink_to_fit();
    assert!(pruned.is_empty());

    // Compact WidgetIcons sparse override and merge semantics.
    let empty_icons = WidgetIcons::default();
    assert!(empty_icons.is_empty());
    let parent = WidgetIcons::default().check(BuiltinIcon::Plus);
    let child = WidgetIcons::default().clear(BuiltinIcon::Minus);
    let merged = parent.merge(&child);
    assert!(matches!(
        merged.resolve(BuiltinIcon::Check),
        IconSource::Builtin(BuiltinIcon::Plus)
    ));
    assert!(matches!(
        merged.resolve(BuiltinIcon::Clear),
        IconSource::Builtin(BuiltinIcon::Minus)
    ));
    assert!(matches!(
        merged.resolve(BuiltinIcon::Search),
        IconSource::Builtin(BuiltinIcon::Search)
    ));
}
