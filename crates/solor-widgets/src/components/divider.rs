//! Horizontal and vertical visual [`Divider`] separators with optional labels.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, IntoElement, Length, Pixels, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, div, px, rgb,
    semantics::{Orientation, Role},
    style::{Background, BorderStyle, Property},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, read_dynamic_style, resolve_material_mode,
    resolve_with_layers, resolved_color, resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    style::{MaterialMode, Part, StateSelector, StylePatch, WidgetStyled},
    theme::{
        MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope, resolve_runtime,
        resolve_scope_stack,
    },
};

const DIVIDER_PARTS: &[&str] = &["line", "label"];

/// Sub-part selectors exposed by [`Divider`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DividerPart {
    /// Hairline stroke spanning the divider axis.
    Line,
    /// Optional text label embedded inside a horizontal divider.
    Label,
}

impl Part for DividerPart {
    fn name(&self) -> &str {
        match self {
            Self::Line => "line",
            Self::Label => "label",
        }
    }
}

/// Primary layout axis of a [`Divider`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DividerOrientation {
    /// Horizontal rule spanning width (default).
    #[default]
    Horizontal,
    /// Vertical rule spanning height inside horizontal containers.
    Vertical,
}

/// Alignment of an embedded label along a horizontal [`Divider`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DividerLabelAlign {
    /// Align label near the start edge.
    Start,
    /// Center label symmetrically between two line segments (default).
    #[default]
    Center,
    /// Align label near the end edge.
    End,
}

#[derive(Clone, Debug, PartialEq)]
struct DividerVisual {
    gap: Pixels,
    opacity: f32,
    line_thickness: Pixels,
    line_color: Rgba,
    line_style: BorderStyle,
    label_color: Rgba,
    label_size: Pixels,
    label_weight: u16,
    padding_top: Pixels,
    padding_right: Pixels,
    padding_bottom: Pixels,
    padding_left: Pixels,
    length: Option<Length>,
}

impl DividerVisual {
    fn error_fallback() -> Self {
        Self {
            gap: px(12.0),
            opacity: 1.0,
            line_thickness: px(1.0),
            line_color: rgb(0xb91c1c),
            line_style: BorderStyle::Solid,
            label_color: rgb(0xb91c1c),
            label_size: px(12.0),
            label_weight: 500,
            padding_top: px(0.0),
            padding_right: px(0.0),
            padding_bottom: px(0.0),
            padding_left: px(0.0),
            length: None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn compute_divider_visual(
    r: &ReadContext<'_>,
    runtime: ThemeRuntime,
    ancestor_scopes: &[ThemeScope],
    instance_scopes: &[ThemeScope],
    variant: Option<&str>,
    instance_patch: &StylePatch,
    validation_cache: &PatchValidationCache,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
    orientation: DividerOrientation,
    thickness_override: Option<Pixels>,
    style_override: Option<BorderStyle>,
    length_override: Option<Length>,
) -> Result<DividerVisual> {
    let state = r.read(runtime.state_signal())?;
    let material_mode = resolve_material_mode(r, runtime, material_pref)?;
    let dynamic_style = read_dynamic_style(r, dynamic_patch)?;

    let build_visual = || -> std::result::Result<DividerVisual, StyleError> {
        let recipe = state.styles.recipe("divider")?;
        if recipe
            .parts
            .iter()
            .any(|part| !DIVIDER_PARTS.contains(&part.as_str()))
        {
            return Err(StyleError::new("divider.parts", "unsupported divider part"));
        }

        let context = build_resolve_context(state, ancestor_scopes, instance_scopes)?;
        validation_cache.validate(state.revision, instance_patch, &context, DIVIDER_PARTS)?;
        if let Some(dynamic) = dynamic_style {
            dynamic.validate(&context, DIVIDER_PARTS)?;
        }

        let states = StateSelector::default();
        let root = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            None,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            None,
        )?;
        let line = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            None,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("line"),
        )?;
        let label = resolve_with_layers(
            recipe,
            variant,
            material_mode,
            None,
            instance_patch,
            dynamic_style,
            &context,
            &states,
            Some("label"),
        )?;

        let recipe_thickness = match orientation {
            DividerOrientation::Horizontal => resolved_px(&line.height, 1.0),
            DividerOrientation::Vertical => resolved_px(&line.width, 1.0),
        }
        .max(px(1.0));
        let line_thickness = thickness_override
            .map(|px_val| px_val.max(px(1.0)))
            .unwrap_or(recipe_thickness);

        let fallback_line_color = rgb(0xe7e9ee);
        let line_color = resolved_color(&line.border_color, fallback_line_color);
        let line_style = style_override
            .or(line.border_style)
            .unwrap_or(BorderStyle::Solid);

        let root_length = match orientation {
            DividerOrientation::Horizontal => match root.width {
                crate::style::Resolved::Value(w) => Some(Length::from(w)),
                _ => None,
            },
            DividerOrientation::Vertical => match root.height {
                crate::style::Resolved::Value(h) => Some(Length::from(h)),
                _ => None,
            },
        };

        Ok(DividerVisual {
            gap: resolved_px(&root.gap, 12.0),
            opacity: resolved_opacity(&root.opacity, 1.0),
            line_thickness,
            line_color,
            line_style,
            label_color: resolved_color(&label.foreground, rgb(0x626c7b)),
            label_size: resolved_px(&label.font_size, 12.0),
            label_weight: label.font_weight.unwrap_or(500),
            padding_top: resolved_px(&root.padding_top, 0.0),
            padding_right: resolved_px(&root.padding_right, 0.0),
            padding_bottom: resolved_px(&root.padding_bottom, 0.0),
            padding_left: resolved_px(&root.padding_left, 0.0),
            length: length_override.or(root_length),
        })
    };

    Ok(build_visual().unwrap_or_else(|_| DividerVisual::error_fallback()))
}

fn line_segment(
    orientation: DividerOrientation,
    visual: Signal<DividerVisual>,
    fixed_len: Option<Pixels>,
) -> solor::Div {
    let mut segment = div();
    match orientation {
        DividerOrientation::Horizontal => {
            segment = segment
                .when_some(fixed_len, |d, w| d.w(w).flex_shrink(0.0))
                .when(fixed_len.is_none(), |d| d.flex_1().min_w(px(0.0)))
                .h(Property::from_signal(visual, |v| {
                    Length::from(v.line_thickness)
                }))
                .bg(Property::from_signal(visual, |v| {
                    if v.line_style == BorderStyle::Solid {
                        Background::Fixed(Fill::Solid(v.line_color))
                    } else {
                        Background::Fixed(Fill::Solid(Rgba::new(0, 0, 0, 0)))
                    }
                }))
                .border_t(Property::from_signal(visual, |v| {
                    if v.line_style == BorderStyle::Solid {
                        AbsoluteLength::from(px(0.0))
                    } else {
                        AbsoluteLength::from(v.line_thickness)
                    }
                }))
                .border_top_color(Property::from_signal(visual, |v| v.line_color))
                .border_style(Property::from_signal(visual, |v| v.line_style));
        }
        DividerOrientation::Vertical => {
            segment = segment
                .flex_1()
                .min_h(px(0.0))
                .w(Property::from_signal(visual, |v| {
                    Length::from(v.line_thickness)
                }))
                .bg(Property::from_signal(visual, |v| {
                    if v.line_style == BorderStyle::Solid {
                        Background::Fixed(Fill::Solid(v.line_color))
                    } else {
                        Background::Fixed(Fill::Solid(Rgba::new(0, 0, 0, 0)))
                    }
                }))
                .border_l(Property::from_signal(visual, |v| {
                    if v.line_style == BorderStyle::Solid {
                        AbsoluteLength::from(px(0.0))
                    } else {
                        AbsoluteLength::from(v.line_thickness)
                    }
                }))
                .border_left_color(Property::from_signal(visual, |v| v.line_color))
                .border_style(Property::from_signal(visual, |v| v.line_style));
        }
    }
    segment
}

/// Horizontal or vertical hairline separator with optional centered or aligned label text.
#[derive(Clone)]
pub struct Divider {
    orientation: DividerOrientation,
    label: Option<Property<SharedString>>,
    label_align: DividerLabelAlign,
    thickness: Option<Pixels>,
    stroke_style: Option<BorderStyle>,
    length: Option<Length>,
    variant: Option<String>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl Default for Divider {
    fn default() -> Self {
        Self::new()
    }
}

impl Divider {
    /// Creates a horizontal hairline divider (`"divider"` recipe).
    pub fn new() -> Self {
        Self {
            orientation: DividerOrientation::Horizontal,
            label: None,
            label_align: DividerLabelAlign::Center,
            thickness: None,
            stroke_style: None,
            length: None,
            variant: None,
            style: StylePatch::default(),
            dynamic_style: None,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Creates a horizontal divider spanning the available width.
    pub fn horizontal() -> Self {
        Self::new()
    }

    /// Creates a vertical divider that stretches along a row's cross axis by default.
    pub fn vertical() -> Self {
        Self::new().orientation(DividerOrientation::Vertical)
    }

    /// Sets horizontal or vertical orientation.
    pub fn orientation(mut self, orientation: DividerOrientation) -> Self {
        self.orientation = orientation;
        self
    }

    /// Sets an inline text label rendered along horizontal dividers (ignored when vertical).
    pub fn label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Sets label placement (`Start`, `Center`, or `End`) when [`Self::label`] is present.
    pub fn label_align(mut self, align: DividerLabelAlign) -> Self {
        self.label_align = align;
        self
    }

    /// Overrides the hairline stroke thickness in logical pixels.
    pub fn thickness(mut self, thickness: Pixels) -> Self {
        self.thickness = Some(thickness.max(px(1.0)));
        self
    }

    /// Renders the divider using a dashed (`true`) or solid (`false`) stroke.
    pub fn dashed(mut self, dashed: bool) -> Self {
        self.stroke_style = Some(if dashed {
            BorderStyle::Dashed
        } else {
            BorderStyle::Solid
        });
        self
    }

    /// Renders the divider using a dotted (`true`) or solid (`false`) stroke.
    pub fn dotted(mut self, dotted: bool) -> Self {
        self.stroke_style = Some(if dotted {
            BorderStyle::Dotted
        } else {
            BorderStyle::Solid
        });
        self
    }

    /// Sets an explicit span along the divider's primary axis (width for horizontal, height for vertical).
    pub fn length(mut self, length: impl Into<Length>) -> Self {
        self.length = Some(length.into());
        self
    }

    /// Selects a named recipe variant (`"default"`, `"subtle"`, `"strong"`, `"dashed"`, `"dotted"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Pins this divider to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading the nearest ancestor [`crate::provide_theme`].
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates this divider's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "divider",
            DIVIDER_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Divider {
    type Part = DividerPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Divider {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let orientation = self.orientation;
        let variant = self.variant;
        let instance_scopes = self.scopes;
        let instance_patch = self.style;
        let dynamic_patch = self.dynamic_style;
        let material_pref = self.material;
        let thickness_override = self.thickness;
        let style_override = self.stroke_style;
        let length_override = self.length;
        let validation_cache = PatchValidationCache::default();

        let visual = cx
            .derived(move |r| {
                compute_divider_visual(
                    r,
                    runtime,
                    &ancestor_scopes,
                    &instance_scopes,
                    variant.as_deref(),
                    &instance_patch,
                    &validation_cache,
                    dynamic_patch,
                    material_pref,
                    orientation,
                    thickness_override,
                    style_override,
                    length_override,
                )
            })
            .expect("divider derived visual signal");

        let mut root = div()
            .flex()
            .items_center()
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
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .role(Role::Group)
            .orientation(match orientation {
                DividerOrientation::Horizontal => Orientation::Horizontal,
                DividerOrientation::Vertical => Orientation::Vertical,
            });

        match orientation {
            DividerOrientation::Horizontal => {
                root = root
                    .flex_row()
                    .flex_shrink(0.0)
                    .w(Property::from_signal(visual, |v| {
                        v.length.unwrap_or(solor::percent(100.0))
                    }))
                    .gap(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.gap)
                    }));

                if let Some(label_prop) = self.label {
                    let (left_fixed, right_fixed) = match self.label_align {
                        DividerLabelAlign::Start => (Some(px(20.0)), None),
                        DividerLabelAlign::Center => (None, None),
                        DividerLabelAlign::End => (None, Some(px(20.0))),
                    };
                    root = root
                        .label(label_prop.clone())
                        .child(line_segment(orientation, visual, left_fixed))
                        .child(
                            text(label_prop)
                                .flex_shrink(0.0)
                                .whitespace_nowrap()
                                .text_size(Property::from_signal(visual, |v| {
                                    AbsoluteLength::from(v.label_size)
                                }))
                                .font_weight(Property::from_signal(visual, |v| v.label_weight))
                                .text_color(Property::from_signal(visual, |v| v.label_color)),
                        )
                        .child(line_segment(orientation, visual, right_fixed));
                } else {
                    root = root.child(line_segment(orientation, visual, None));
                }
            }
            DividerOrientation::Vertical => {
                let explicit_length = self.length.is_some();
                root = root
                    .flex_col()
                    .flex_shrink(0.0)
                    .min_h(px(16.0))
                    .when(!explicit_length, |d| d.self_stretch())
                    .h(Property::from_signal(visual, |v| {
                        v.length.unwrap_or(Length::Auto)
                    }))
                    .child(line_segment(orientation, visual, None));
            }
        }

        root
    }
}
