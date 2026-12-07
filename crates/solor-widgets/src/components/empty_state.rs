//! Centered placeholder [`EmptyState`] card with icon or custom illustration, title,
//! supporting description, and call-to-action controls.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Pixels, ReadContext, Render,
    Rgba, SharedString, Signal, Styled, div, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, Property, TextAlign},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, read_dynamic_style,
    resolve_material_mode, resolve_with_layers, resolved_background, resolved_border_fill,
    resolved_color, resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

const EMPTY_STATE_PARTS: &[&str] = &["icon", "title", "description", "actions"];

/// Sub-part selectors exposed by [`EmptyState`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EmptyStatePart {
    /// Circular icon badge container.
    Icon,
    /// Primary heading copy.
    Title,
    /// Optional supporting description copy.
    Description,
    /// Action button container row.
    Actions,
}

impl Part for EmptyStatePart {
    fn name(&self) -> &str {
        match self {
            Self::Icon => "icon",
            Self::Title => "title",
            Self::Description => "description",
            Self::Actions => "actions",
        }
    }
}

fn empty_state_size_patch(size: ControlSize) -> Option<StylePatch> {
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

#[derive(Clone, Debug, PartialEq)]
struct EmptyStateVisual {
    width: Length,
    padding_top: Pixels,
    padding_right: Pixels,
    padding_bottom: Pixels,
    padding_left: Pixels,
    gap: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: Pixels,
    border_style: BorderStyle,
    border_fill: Fill,
    opacity: f32,
    icon_box_w: Pixels,
    icon_box_h: Pixels,
    icon_radius: AbsoluteLength,
    icon_bg: Fill,
    icon_border_width: Pixels,
    icon_border_fill: Fill,
    icon_fg: Rgba,
    glyph_size: Pixels,
    title_fg: Rgba,
    title_size: Pixels,
    title_weight: u16,
    desc_fg: Rgba,
    desc_size: Pixels,
    desc_weight: u16,
    actions_gap: Pixels,
}

impl EmptyStateVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: Length::Auto,
            padding_top: px(32.0),
            padding_right: px(28.0),
            padding_bottom: px(32.0),
            padding_left: px(28.0),
            gap: px(14.0),
            radius: px(12.0).into(),
            bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            opacity: 1.0,
            icon_box_w: px(48.0),
            icon_box_h: px(48.0),
            icon_radius: px(24.0).into(),
            icon_bg: Fill::Solid(rgb(0xf4f5f7)),
            icon_border_width: px(1.0),
            icon_border_fill: Fill::Solid(err),
            icon_fg: err,
            glyph_size: px(22.0),
            title_fg: err,
            title_size: px(15.0),
            title_weight: 600,
            desc_fg: err,
            desc_size: px(13.0),
            desc_weight: 400,
            actions_gap: px(8.0),
        }
    }
}

#[derive(Clone)]
struct EmptyStateConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    validation_cache: PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

impl EmptyStateConfig {
    fn compute_visual(&self, r: &ReadContext<'_>) -> Result<EmptyStateVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<EmptyStateVisual, StyleError> {
            let recipe = state.styles.recipe("empty_state")?;
            if recipe
                .parts
                .iter()
                .any(|part| !EMPTY_STATE_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "empty_state.parts",
                    "unsupported empty_state part",
                ));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                EMPTY_STATE_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, EMPTY_STATE_PARTS)?;
            }

            let states = build_state_selector(false, false, false, false, false, false);
            let resolve = |part: Option<&str>| {
                resolve_with_layers(
                    recipe,
                    self.variant.as_deref(),
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    &states,
                    part,
                )
            };

            let root = resolve(None)?;
            let icon = resolve(Some("icon"))?;
            let title = resolve(Some("title"))?;
            let desc = resolve(Some("description"))?;
            let actions = resolve(Some("actions"))?;

            let transparent = Rgba::new(0, 0, 0, 0);
            let fg = resolved_color(&root.foreground, rgb(0x1f2329));
            let icon_w = resolved_px(&icon.width, 48.0);
            let icon_h = resolved_px(&icon.height, 48.0);

            Ok(EmptyStateVisual {
                width: match root.width {
                    Resolved::Value(w) => Length::from(w),
                    _ => Length::Auto,
                },
                padding_top: resolved_px(&root.padding_top, 32.0),
                padding_right: resolved_px(&root.padding_right, 28.0),
                padding_bottom: resolved_px(&root.padding_bottom, 32.0),
                padding_left: resolved_px(&root.padding_left, 28.0),
                gap: resolved_px(&root.gap, 14.0),
                radius: resolved_px(&root.radius, 12.0).into(),
                bg: resolved_background(&root, transparent),
                border_width: resolved_px(&root.border_width, 1.0),
                border_style: root.border_style.unwrap_or(BorderStyle::Solid),
                border_fill: resolved_border_fill(&root, transparent),
                opacity: resolved_opacity(&root.opacity, 1.0),
                icon_box_w: icon_w,
                icon_box_h: icon_h,
                icon_radius: resolved_px(&icon.radius, icon_w.get() * 0.5).into(),
                icon_bg: resolved_background(&icon, rgb(0xf4f5f7)),
                icon_border_width: resolved_px(&icon.border_width, 1.0),
                icon_border_fill: resolved_border_fill(&icon, rgb(0xe7e9ee)),
                icon_fg: resolved_color(&icon.foreground, rgb(0x525b68)),
                glyph_size: px((icon_w.get() * 0.45).clamp(16.0, 28.0)),
                title_fg: resolved_color(&title.foreground, fg),
                title_size: resolved_px(&title.font_size, 15.0),
                title_weight: title.font_weight.unwrap_or(600),
                desc_fg: resolved_color(&desc.foreground, rgb(0x525b68)),
                desc_size: resolved_px(&desc.font_size, 13.0),
                desc_weight: desc.font_weight.unwrap_or(400),
                actions_gap: resolved_px(&actions.gap, 8.0),
            })
        };

        Ok(build().unwrap_or_else(|_| EmptyStateVisual::error_fallback()))
    }
}

/// Centered placeholder block shown when a table, search, or view has no content.
pub struct EmptyState {
    title: Property<SharedString>,
    description: Option<Property<SharedString>>,
    icon: Option<IconSource>,
    illustration: Option<AnyElement>,
    actions: Vec<AnyElement>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl EmptyState {
    /// Creates an [`EmptyState`] displaying `title` and a neutral default icon badge.
    pub fn new(title: impl Into<Property<SharedString>>) -> Self {
        Self {
            title: title.into(),
            description: None,
            icon: None,
            illustration: None,
            actions: Vec::new(),
            size: None,
            variant: None,
            icons: WidgetIcons::default(),
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Sets explanatory copy rendered below the title.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Sets the icon shown inside the centered circular badge (ignored if [`Self::illustration`] is set).
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Replaces the default icon badge with an arbitrary illustration element.
    pub fn illustration(mut self, element: impl IntoElement + 'static) -> Self {
        self.illustration = Some(element.into_element());
        self
    }

    /// Appends an action element (such as a primary or secondary [`super::Button`]).
    pub fn action(mut self, action: impl IntoElement + 'static) -> Self {
        self.actions.push(action.into_element());
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named `"empty_state"` recipe variant (`"default"`, `"card"`, or `"dashed"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides widget icons.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets how this widget resolves theme surfaces and materials.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds material resolution dynamically to a reactive signal.
    pub fn material_mode_signal(mut self, mode: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(mode);
        self
    }

    /// Appends a theme scope layer applied when resolving this component's recipe.
    pub fn scope(mut self, scope: impl Into<ThemeScope>) -> Self {
        self.scopes.push(scope.into());
        self
    }

    /// Overrides the theme runtime used by this widget.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Binds a reactive [`StylePatch`] layered on top of static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates the recipe, parts, variant, and instance patches against `context` and `styles`.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "empty_state",
            EMPTY_STATE_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for EmptyState {
    type Part = EmptyStatePart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for EmptyState {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = resolve_icons(cx, &self.icons);

        let cfg = EmptyStateConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(empty_state_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };

        let visual = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute_visual(r)
            })
            .expect("empty state visual");

        let icon_fg = cx
            .derived(move |r| Ok(r.read(visual)?.icon_fg))
            .expect("empty state icon fg");

        let visual_header = if let Some(illustration) = self.illustration {
            illustration
        } else {
            let source = self
                .icon
                .unwrap_or_else(|| resolved_icons.resolve(BuiltinIcon::Info));
            let glyph = source.render(
                &IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.glyph_size)),
                    color: icon_fg,
                },
                cx,
            );
            div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .w(Property::from_signal(visual, |v| {
                    Length::from(v.icon_box_w)
                }))
                .h(Property::from_signal(visual, |v| {
                    Length::from(v.icon_box_h)
                }))
                .rounded(Property::from_signal(visual, |v| v.icon_radius))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.icon_bg.clone())
                }))
                .border(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.icon_border_width)
                }))
                .border_style(BorderStyle::Solid)
                .border_fill(Property::from_signal(visual, |v| {
                    v.icon_border_fill.clone()
                }))
                .child(glyph)
                .into_element()
        };

        let mut text_group = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(5.0))
            .max_w(px(420.0))
            .child(
                text(self.title.clone())
                    .text_align(TextAlign::Center)
                    .text_color(Property::from_signal(visual, |v| v.title_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.title_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.title_weight)),
            );

        if let Some(desc_prop) = self.description {
            text_group = text_group.child(
                text(desc_prop)
                    .text_align(TextAlign::Center)
                    .text_color(Property::from_signal(visual, |v| v.desc_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.desc_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.desc_weight)),
            );
        }

        let actions_row = (!self.actions.is_empty()).then(|| {
            let mut row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .justify_center()
                .pt(px(2.0))
                .gap(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.actions_gap)
                }));
            for action in self.actions {
                row = row.child(action);
            }
            row
        });

        div()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .w(Property::from_signal(visual, |v| v.width))
            .pt(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_top)
            }))
            .pr(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_right)
            }))
            .pb(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_bottom)
            }))
            .pl(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.padding_left)
            }))
            .gap(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.gap)
            }))
            .rounded(Property::from_signal(visual, |v| v.radius))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .role(Role::Region)
            .label(self.title)
            .child(visual_header)
            .child(text_group)
            .when_some(actions_row, |d, row| d.child(row))
    }
}
