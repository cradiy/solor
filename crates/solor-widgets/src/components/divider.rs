//! Horizontal and vertical visual [`Divider`] separators with optional labels.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    Context, Div, Fill, IntoElement, Length, Pixels, ReadContext, Render, Rgba, SharedString,
    Signal, Styled, div, px,
    semantics::{Orientation, Role},
    style::{Background, BorderStyle, Property, StyleRefinement},
    text,
};

use crate::appearance::{DividerSpec, DividerStyle, WidgetThemeRuntime, resolve_widget_theme};

type DividerStyleFn = Rc<dyn Fn(&mut DividerStyle)>;
type DividerStyleCxFn = Rc<dyn Fn(&mut DividerStyle, &ReadContext<'_>) -> Result<()>>;
type DividerDecoratorFn = Box<dyn FnOnce(Div, Signal<DividerStyle>, &mut Context<'_>) -> Div>;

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

fn line_segment(
    orientation: DividerOrientation,
    visual: Signal<DividerStyle>,
    fixed_len: Option<Pixels>,
) -> Div {
    let mut segment = div();
    match orientation {
        DividerOrientation::Horizontal => {
            segment = segment
                .when_some(fixed_len, |d, w| d.w(w).flex_shrink(0.0))
                .when(fixed_len.is_none(), |d| d.flex_1().min_w(px(0.0)))
                .bind_base_style(visual, true, |v, s| {
                    let is_solid = v.line_style == BorderStyle::Solid;
                    s.h(Length::from(v.line_thickness))
                        .bg(Background::Fixed(Fill::Solid(if is_solid {
                            v.line_color
                        } else {
                            Rgba::new(0, 0, 0, 0)
                        })))
                        .border_t(if is_solid { px(0.0) } else { v.line_thickness })
                        .border_top_color(v.line_color)
                        .border_style(v.line_style)
                });
        }
        DividerOrientation::Vertical => {
            segment = segment
                .flex_1()
                .min_h(px(0.0))
                .bind_base_style(visual, true, |v, s| {
                    let is_solid = v.line_style == BorderStyle::Solid;
                    s.w(Length::from(v.line_thickness))
                        .bg(Background::Fixed(Fill::Solid(if is_solid {
                            v.line_color
                        } else {
                            Rgba::new(0, 0, 0, 0)
                        })))
                        .border_l(if is_solid { px(0.0) } else { v.line_thickness })
                        .border_left_color(v.line_color)
                        .border_style(v.line_style)
                });
        }
    }
    segment
}

/// Horizontal or vertical hairline separator with optional centered or aligned label text.
pub struct Divider {
    orientation: DividerOrientation,
    label: Option<Property<SharedString>>,
    label_align: DividerLabelAlign,
    thickness: Option<Pixels>,
    stroke_style: Option<BorderStyle>,
    length: Option<Length>,
    variant: Option<String>,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_override: Option<DividerStyleFn>,
    style_cx_override: Option<DividerStyleCxFn>,
    decorator: Option<DividerDecoratorFn>,
}

impl Default for Divider {
    fn default() -> Self {
        Self::new()
    }
}

impl Divider {
    /// Creates a horizontal hairline divider.
    pub fn new() -> Self {
        Self {
            orientation: DividerOrientation::Horizontal,
            label: None,
            label_align: DividerLabelAlign::Center,
            thickness: None,
            stroke_style: None,
            length: None,
            variant: None,
            theme: None,
            user_style: StyleRefinement::default(),
            style_override: None,
            style_cx_override: None,
            decorator: None,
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

    /// Selects a named variant (`"default"`, `"subtle"`, `"strong"`, `"dashed"`, `"dotted"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of reading the nearest ancestor
    /// [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`DividerStyle`] in pure Rust.
    pub fn style_with(mut self, f: impl Fn(&mut DividerStyle) + 'static) -> Self {
        self.style_override = Some(Rc::new(f));
        self
    }

    /// Customizes the resolved [`DividerStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut DividerStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_cx_override = Some(Rc::new(f));
        self
    }

    /// Applies a structural or custom-paint decorator to the divider's root [`Div`].
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, Signal<DividerStyle>, &mut Context<'_>) -> Div + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Divider {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Divider {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let theme_runtime = resolve_widget_theme(cx, self.theme);
        let orientation = self.orientation;
        let variant = self.variant;
        let thickness_override = self.thickness;
        let style_override = self.stroke_style;
        let length_override = self.length;
        let custom_style = self.style_override;
        let custom_style_cx = self.style_cx_override;

        let visual = cx
            .derived(move |r| {
                let spec = DividerSpec {
                    variant: variant.as_deref(),
                    orientation,
                };
                let mut resolved = match theme_runtime {
                    Some(rt) => r.read(rt.state_signal())?.theme.divider_style(spec),
                    None => DividerStyle::unstyled(spec),
                };
                if let Some(t) = thickness_override {
                    resolved.line_thickness = t.max(px(1.0));
                }
                if let Some(st) = style_override {
                    resolved.line_style = st;
                }
                if let Some(len) = length_override {
                    resolved.length = Some(len);
                }
                if let Some(f) = &custom_style {
                    f(&mut resolved);
                }
                if let Some(f) = &custom_style_cx {
                    f(&mut resolved, r)?;
                }
                resolved.line_thickness = resolved.line_thickness.max(px(1.0));
                Ok(resolved)
            })
            .expect("divider derived visual signal");

        let mut root = div()
            .flex()
            .items_center()
            .bind_base_style(visual, true, move |v, s| {
                let s = s
                    .pt(v.padding.top)
                    .pr(v.padding.right)
                    .pb(v.padding.bottom)
                    .pl(v.padding.left)
                    .opacity(v.opacity);
                match orientation {
                    DividerOrientation::Horizontal => {
                        s.w(v.length.unwrap_or(solor::percent(100.0))).gap(v.gap)
                    }
                    DividerOrientation::Vertical => s.h(v.length.unwrap_or(Length::Auto)),
                }
            })
            .role(Role::Group)
            .orientation(match orientation {
                DividerOrientation::Horizontal => Orientation::Horizontal,
                DividerOrientation::Vertical => Orientation::Vertical,
            });

        match orientation {
            DividerOrientation::Horizontal => {
                root = root.flex_row().flex_shrink(0.0);

                if let Some(label_prop) = self.label {
                    let (left_fixed, right_fixed) = match self.label_align {
                        DividerLabelAlign::Start => (Some(px(20.0)), None),
                        DividerLabelAlign::Center => (None, None),
                        DividerLabelAlign::End => (None, Some(px(20.0))),
                    };
                    let mut label_el = text(label_prop.clone())
                        .flex_shrink(0.0)
                        .whitespace_nowrap()
                        .bind_base_style(visual, true, |v, s| {
                            s.text_size(v.label_size)
                                .font_weight(v.label_weight)
                                .text_color(v.label_color)
                        });
                    label_el.style().refine_text(&self.user_style);
                    root = root
                        .label(label_prop)
                        .child(line_segment(orientation, visual, left_fixed))
                        .child(label_el)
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
                    .child(line_segment(orientation, visual, None));
            }
        }

        if let Some(decorator) = self.decorator {
            root = decorator(root, visual, cx);
        }
        root.style().refine(&self.user_style);
        root
    }
}
