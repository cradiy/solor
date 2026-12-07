//! Theme-aware scroll viewports ([`ScrollArea`]) and standalone scrollbars ([`ThemedScrollbar`]).
use std::rc::Rc;

use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, ListScrollHandle, Pixels,
    ReadContext, Render, Rgba, ScrollAxis, ScrollHandle, Scrollbar, ScrollbarThumbStyle, Signal,
    StyleRefinement, Styled, component, div, horizontal_scrollbar,
    layout::{Origin, Size},
    px, scrollbar,
    style::{Background, BorderStyle, Property},
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, read_dynamic_style,
    resolve_material_mode, resolve_with_layers, resolved_color, resolved_px,
    validate_component_style,
};
use crate::{
    style::{ComputedStyle, MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

const SCROLL_AREA_PARTS: &[&str] = &["viewport", "track", "thumb", "corner"];

fn part(name: &str) -> PartName {
    PartName(name.into())
}

/// Sub-part selectors exposed by [`ScrollArea`] and [`ThemedScrollbar`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ScrollAreaPart {
    /// Clipped scrollable viewport area.
    Viewport,
    /// Interactive rail/track hosting a scrollbar thumb.
    Track,
    /// Draggable scrollbar thumb pill.
    Thumb,
    /// Corner intersection box shown between vertical and horizontal tracks in gutter mode.
    Corner,
}

impl Part for ScrollAreaPart {
    fn name(&self) -> &str {
        match self {
            Self::Viewport => "viewport",
            Self::Track => "track",
            Self::Thumb => "thumb",
            Self::Corner => "corner",
        }
    }
}

/// Scrollable axes enabled on a [`ScrollArea`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollAreaAxis {
    /// Scroll vertically only (default).
    #[default]
    Vertical,
    /// Scroll horizontally only.
    Horizontal,
    /// Scroll along both vertical and horizontal axes.
    Both,
}

impl ScrollAreaAxis {
    fn has_vertical(self) -> bool {
        matches!(self, Self::Vertical | Self::Both)
    }

    fn has_horizontal(self) -> bool {
        matches!(self, Self::Horizontal | Self::Both)
    }
}

/// Visibility policy for scrollbars attached to a [`ScrollArea`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollbarVisibility {
    /// Show the scrollbar whenever content overflows along its axis (default).
    #[default]
    Always,
    /// Hide the thumb until the pointer hovers the scroll area or drags the thumb.
    Hover,
    /// Allow scrolling via pointer/programmatic handles without rendering scrollbar tracks.
    Hidden,
}

/// Layout placement mode for scrollbars inside a [`ScrollArea`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ScrollbarMode {
    /// Float scrollbars above the viewport edges without consuming layout width/height (default).
    #[default]
    Overlay,
    /// Reserve dedicated track gutters beside or below the viewport.
    Gutter,
}

#[derive(Clone)]
struct ScrollStyleContext {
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

struct ResolvedScrollParts {
    shell: ComputedStyle,
    viewport: ComputedStyle,
    thumbs: [ComputedStyle; 3],
    tracks: [ComputedStyle; 2],
    corner: ComputedStyle,
}

impl ScrollStyleContext {
    fn resolve(
        &self,
        r: &ReadContext<'_>,
    ) -> anyhow::Result<Result<ResolvedScrollParts, StyleError>> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> Result<_, StyleError> {
            let recipe = state.styles.recipe("scroll_area")?;
            if recipe
                .parts
                .iter()
                .any(|p| !SCROLL_AREA_PARTS.contains(&p.as_str()))
            {
                return Err(StyleError::new(
                    "scroll_area.parts",
                    "unsupported scroll_area part",
                ));
            }

            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                SCROLL_AREA_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, SCROLL_AREA_PARTS)?;
            }

            let variant = self.variant.as_deref();
            let rest_state = build_state_selector(false, false, false, false, false, false);
            let hover_state = build_state_selector(false, true, false, false, false, false);
            let press_state = build_state_selector(false, true, true, false, false, false);

            let resolve_part = |part_name: Option<&str>, selector: &crate::style::StateSelector| {
                resolve_with_layers(
                    recipe,
                    variant,
                    material_mode,
                    self.size_layer.as_ref(),
                    &self.instance_patch,
                    dynamic_style,
                    &context,
                    selector,
                    part_name,
                )
            };

            let shell = resolve_part(None, &rest_state)?;
            let viewport = resolve_part(Some("viewport"), &rest_state)?;
            let thumb_rest = resolve_part(Some("thumb"), &rest_state)?;
            let thumb_hover = resolve_part(Some("thumb"), &hover_state)?;
            let thumb_drag = resolve_part(Some("thumb"), &press_state)?;
            let track_rest = resolve_part(Some("track"), &rest_state)?;
            let track_hover = resolve_part(Some("track"), &hover_state)?;
            let corner = resolve_part(Some("corner"), &rest_state)?;

            Ok(ResolvedScrollParts {
                shell,
                viewport,
                thumbs: [thumb_rest, thumb_hover, thumb_drag],
                tracks: [track_rest, track_hover],
                corner,
            })
        };

        Ok(build())
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ScrollbarVisual {
    shell_width: Length,
    shell_height: Length,
    shell_min_width: Length,
    shell_min_height: Length,
    shell_bg: Fill,
    shell_border_width: AbsoluteLength,
    shell_border_style: BorderStyle,
    shell_border_color: Rgba,
    shell_radius: AbsoluteLength,
    viewport_padding_top: AbsoluteLength,
    viewport_padding_right: AbsoluteLength,
    viewport_padding_bottom: AbsoluteLength,
    viewport_padding_left: AbsoluteLength,
    track_size: Pixels,
    track_padding: Pixels,
    track_radius: Pixels,
    track_bg: Rgba,
    track_hover_bg: Rgba,
    thumb_width_rest: Pixels,
    thumb_width_active: Pixels,
    thumb_min_length: Pixels,
    thumb_radius: Pixels,
    thumb_bg_rest: Rgba,
    thumb_bg_hover: Rgba,
    thumb_bg_drag: Rgba,
    corner_bg: Rgba,
}

impl ScrollbarVisual {
    fn fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            shell_width: Length::Auto,
            shell_height: Length::Auto,
            shell_min_width: Length::from(px(0.0)),
            shell_min_height: Length::from(px(0.0)),
            shell_bg: Fill::from(transparent),
            shell_border_width: px(0.0).into(),
            shell_border_style: BorderStyle::None,
            shell_border_color: transparent,
            shell_radius: px(0.0).into(),
            viewport_padding_top: px(0.0).into(),
            viewport_padding_right: px(0.0).into(),
            viewport_padding_bottom: px(0.0).into(),
            viewport_padding_left: px(0.0).into(),
            track_size: px(10.0),
            track_padding: px(2.0),
            track_radius: px(5.0),
            track_bg: transparent,
            track_hover_bg: Rgba::new(120, 128, 140, 38),
            thumb_width_rest: px(4.0),
            thumb_width_active: px(6.0),
            thumb_min_length: px(24.0),
            thumb_radius: px(4.0),
            thumb_bg_rest: Rgba::new(120, 128, 140, 108),
            thumb_bg_hover: Rgba::new(120, 128, 140, 184),
            thumb_bg_drag: Rgba::new(40, 102, 199, 217),
            corner_bg: transparent,
        }
    }
}

fn scroll_area_size_patch(size: Option<ControlSize>) -> Option<StylePatch> {
    let size = size?;
    Some(match size {
        ControlSize::Sm => StylePatch::default()
            .part(part("track"), |s| s.w(px(8.0)).p(px(1.5)).rounded(px(4.0)))
            .part(part("thumb"), |s| {
                s.w(px(3.0))
                    .min_h(px(20.0))
                    .rounded(px(3.0))
                    .hover(|h| h.w(px(5.0)))
                    .pressed(|p| p.w(px(5.0)))
            }),
        ControlSize::Md => StylePatch::default(),
        ControlSize::Lg => StylePatch::default()
            .part(part("track"), |s| s.w(px(12.0)).p(px(2.0)).rounded(px(6.0)))
            .part(part("thumb"), |s| {
                s.w(px(5.0))
                    .min_h(px(28.0))
                    .rounded(px(5.0))
                    .hover(|h| h.w(px(8.0)))
                    .pressed(|p| p.w(px(8.0)))
            }),
    })
}

fn resolved_length_or_auto(prop: &Resolved<Pixels>) -> Length {
    match prop {
        Resolved::Value(v) => Length::from(*v),
        Resolved::Clear | Resolved::Unset => Length::Auto,
    }
}

fn compute_scrollbar_visual(
    r: &ReadContext<'_>,
    style_cx: &ScrollStyleContext,
) -> anyhow::Result<ScrollbarVisual> {
    let parts = match style_cx.resolve(r)? {
        Ok(resolved) => resolved,
        Err(_) => return Ok(ScrollbarVisual::fallback()),
    };

    let [thumb_rest, thumb_hover, thumb_drag] = parts.thumbs;
    let [track_rest, track_hover] = parts.tracks;
    let shell = parts.shell;
    let viewport = parts.viewport;
    let corner = parts.corner;

    let transparent = Rgba::new(0, 0, 0, 0);
    let shell_bg_color = resolved_color(&shell.background, transparent);
    let shell_border_width = resolved_px(&shell.border_width, 0.0);
    let shell_border_style = shell
        .border_style
        .unwrap_or(if shell_border_width > px(0.0) {
            BorderStyle::Solid
        } else {
            BorderStyle::None
        });

    let track_size = resolved_px(&track_rest.width, 10.0);
    let track_padding = resolved_px(&track_rest.padding_left, 2.0);
    let track_radius = resolved_px(&track_rest.radius, 5.0);
    let track_bg = resolved_color(&track_rest.background, transparent);
    let track_hover_bg = resolved_color(&track_hover.background, Rgba::new(120, 128, 140, 38));

    let thumb_width_rest = resolved_px(&thumb_rest.width, 4.0);
    let thumb_width_active = resolved_px(&thumb_hover.width, 6.0).max(thumb_width_rest);
    let thumb_min_length = resolved_px(&thumb_rest.min_height, 24.0);
    let thumb_radius = resolved_px(&thumb_rest.radius, 4.0);
    let thumb_bg_rest = resolved_color(&thumb_rest.background, Rgba::new(120, 128, 140, 108));
    let thumb_bg_hover = resolved_color(&thumb_hover.background, Rgba::new(120, 128, 140, 184));
    let thumb_bg_drag = resolved_color(&thumb_drag.background, Rgba::new(40, 102, 199, 217));
    let corner_bg = resolved_color(&corner.background, transparent);

    Ok(ScrollbarVisual {
        shell_width: resolved_length_or_auto(&shell.width),
        shell_height: resolved_length_or_auto(&shell.height),
        shell_min_width: Length::from(resolved_px(&shell.min_width, 0.0)),
        shell_min_height: Length::from(resolved_px(&shell.min_height, 0.0)),
        shell_bg: Fill::from(shell_bg_color),
        shell_border_width: shell_border_width.into(),
        shell_border_style,
        shell_border_color: resolved_color(&shell.border_color, transparent),
        shell_radius: resolved_px(&shell.radius, 0.0).into(),
        viewport_padding_top: resolved_px(&viewport.padding_top, 0.0).into(),
        viewport_padding_right: resolved_px(&viewport.padding_right, 0.0).into(),
        viewport_padding_bottom: resolved_px(&viewport.padding_bottom, 0.0).into(),
        viewport_padding_left: resolved_px(&viewport.padding_left, 0.0).into(),
        track_size,
        track_padding,
        track_radius,
        track_bg,
        track_hover_bg,
        thumb_width_rest,
        thumb_width_active,
        thumb_min_length,
        thumb_radius,
        thumb_bg_rest,
        thumb_bg_hover,
        thumb_bg_drag,
        corner_bg,
    })
}

#[derive(Clone)]
enum ThemedScrollbarSource {
    Vertical(ScrollHandle),
    Horizontal(ScrollHandle),
    List(ListScrollHandle),
}

impl ThemedScrollbarSource {
    fn axis(&self) -> ScrollAxis {
        match self {
            Self::Vertical(_) | Self::List(_) => ScrollAxis::Vertical,
            Self::Horizontal(_) => ScrollAxis::Horizontal,
        }
    }

    fn into_core_scrollbar(self) -> Scrollbar {
        match self {
            Self::Vertical(handle) => scrollbar(&handle),
            Self::Horizontal(handle) => horizontal_scrollbar(&handle),
            Self::List(handle) => scrollbar(&handle),
        }
    }
}

fn build_themed_scrollbar(
    source: ThemedScrollbarSource,
    visual: Signal<ScrollbarVisual>,
    fallback: ScrollbarVisual,
    auto_hide: bool,
    reveal: Option<Signal<bool>>,
    track_style: Option<&StyleRefinement>,
) -> Scrollbar {
    let axis = source.axis();
    let mut bar = source
        .into_core_scrollbar()
        .p(Property::from_signal(visual, |v| {
            AbsoluteLength::from(v.track_padding)
        }))
        .auto_hide(auto_hide)
        .thumb_style(ScrollbarThumbStyle {
            fill: fallback.thumb_bg_rest.into(),
            hover_fill: fallback.thumb_bg_hover.into(),
            drag_fill: fallback.thumb_bg_drag.into(),
            idle_width: fallback.thumb_width_rest,
            radius: fallback.thumb_radius,
            min_length: fallback.thumb_min_length,
        });

    bar = match axis {
        ScrollAxis::Vertical => bar.w(Property::from_signal(visual, |v| {
            Length::from(v.track_size)
        })),
        ScrollAxis::Horizontal => bar.h(Property::from_signal(visual, |v| {
            Length::from(v.track_size)
        })),
    };

    if let Some(sig) = reveal {
        bar = bar.reveal_when(sig);
    }

    if let Some(extra) = track_style {
        bar.style().refine(extra);
    }

    bar.paint_with(move |paint_cx, state| {
        let v = paint_cx.read(visual).unwrap_or(&fallback);
        let active = state.hovered || state.dragging;
        let track_fill = if active { v.track_hover_bg } else { v.track_bg };
        if track_fill.alpha > 0 {
            paint_cx.fill_rounded_rect(
                Origin::default(),
                paint_cx.size,
                v.track_radius,
                track_fill,
            )?;
        }

        let target_thickness = if active {
            v.thumb_width_active
        } else {
            v.thumb_width_rest
        };
        let thumb_fill = if state.dragging {
            v.thumb_bg_drag
        } else if active {
            v.thumb_bg_hover
        } else {
            v.thumb_bg_rest
        };

        let (thickness, origin, size) = match state.axis {
            ScrollAxis::Vertical => {
                let thickness = target_thickness.min(paint_cx.size.width);
                let x = (paint_cx.size.width - thickness - px(1.0)).max(px(0.0));
                (
                    thickness,
                    Origin {
                        x,
                        y: state.thumb_start,
                    },
                    Size {
                        width: thickness,
                        height: state.thumb_length,
                    },
                )
            }
            ScrollAxis::Horizontal => {
                let thickness = target_thickness.min(paint_cx.size.height);
                let y = (paint_cx.size.height - thickness - px(1.0)).max(px(0.0));
                (
                    thickness,
                    Origin {
                        x: state.thumb_start,
                        y,
                    },
                    Size {
                        width: state.thumb_length,
                        height: thickness,
                    },
                )
            }
        };

        let radius = (thickness * 0.5).min(v.thumb_radius);
        paint_cx.fill_rounded_rect(origin, size, radius, thumb_fill)
    })
}

/// Standalone theme-aware scrollbar bound to a [`ScrollHandle`] or [`ListScrollHandle`].
pub struct ThemedScrollbar {
    source: ThemedScrollbarSource,
    auto_hide: bool,
    reveal: Option<Signal<bool>>,
    track_style: StyleRefinement,
    theme: Option<ThemeRuntime>,
    scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    material: MaterialPreference,
}

impl ThemedScrollbar {
    fn new(source: ThemedScrollbarSource) -> Self {
        Self {
            source,
            auto_hide: false,
            reveal: None,
            track_style: StyleRefinement::default(),
            theme: None,
            scopes: Vec::new(),
            variant: None,
            size: None,
            style: StylePatch::default(),
            dynamic_style: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Creates a vertical themed scrollbar bound to a [`ScrollHandle`].
    pub fn vertical(handle: &ScrollHandle) -> Self {
        Self::new(ThemedScrollbarSource::Vertical(handle.clone()))
    }

    /// Creates a horizontal themed scrollbar bound to a [`ScrollHandle`].
    pub fn horizontal(handle: &ScrollHandle) -> Self {
        Self::new(ThemedScrollbarSource::Horizontal(handle.clone()))
    }

    /// Creates a vertical themed scrollbar bound to a [`ListScrollHandle`].
    pub fn for_list(handle: &ListScrollHandle) -> Self {
        Self::new(ThemedScrollbarSource::List(handle.clone()))
    }

    /// Hides the resting thumb until the track is hovered, dragged, or revealed via [`Self::reveal_when`].
    pub fn auto_hide(mut self, enabled: bool) -> Self {
        self.auto_hide = enabled;
        self
    }

    /// Reveals an auto-hidden scrollbar whenever `visible` is true.
    pub fn reveal_when(mut self, visible: Signal<bool>) -> Self {
        self.reveal = Some(visible);
        self
    }

    /// Refines the underlying [`solor::Scrollbar`] track layout styling (for example positioning or sizing).
    pub fn track_style(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.track_style = f(self.track_style);
        self
    }

    /// Positions a vertical scrollbar as an overlay pinned to the trailing edge of a `.relative()` container.
    pub fn overlay_vertical(self, top: Pixels, bottom: Pixels, right: Pixels) -> Self {
        self.track_style(|s| s.absolute().top(top).bottom(bottom).right(right))
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading it from ancestor `provide_theme`.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named recipe variant (`"default"`, `"thin"`, `"classic"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies a semantic control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Overrides the surface material mode.
    pub fn material(mut self, material: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(material);
        self
    }

    /// Validates style patches against the resolved theme and `"scroll_area"` recipe.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "scroll_area",
            SCROLL_AREA_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for ThemedScrollbar {
    type Part = ScrollAreaPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for ThemedScrollbar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let style_cx = Rc::new(ScrollStyleContext {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: scroll_area_size_patch(self.size),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });

        let visual = cx
            .derived({
                let style_cx = Rc::clone(&style_cx);
                move |r| compute_scrollbar_visual(r, &style_cx)
            })
            .expect("scrollbar visual");
        let initial = cx.read(visual).expect("scrollbar visual").clone();

        build_themed_scrollbar(
            self.source,
            visual,
            initial,
            self.auto_hide,
            self.reveal,
            Some(&self.track_style),
        )
    }
}

/// Scrollable viewport container with themed overlay or gutter scrollbars.
pub struct ScrollArea {
    content: AnyElement,
    axis: ScrollAreaAxis,
    visibility: ScrollbarVisibility,
    mode: ScrollbarMode,
    handle: Option<ScrollHandle>,
    outer_style: StyleRefinement,
    theme: Option<ThemeRuntime>,
    scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size: Option<ControlSize>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    material: MaterialPreference,
}

impl ScrollArea {
    /// Creates a vertically scrolling container using overlay scrollbars by default.
    pub fn new(content: impl IntoElement) -> Self {
        Self {
            content: content.into_element(),
            axis: ScrollAreaAxis::Vertical,
            visibility: ScrollbarVisibility::Always,
            mode: ScrollbarMode::Overlay,
            handle: None,
            outer_style: StyleRefinement::default(),
            theme: None,
            scopes: Vec::new(),
            variant: None,
            size: None,
            style: StylePatch::default(),
            dynamic_style: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Configures which scroll axes are enabled.
    pub fn axis(mut self, axis: ScrollAreaAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Enables vertical-only scrolling.
    pub fn vertical(self) -> Self {
        self.axis(ScrollAreaAxis::Vertical)
    }

    /// Enables horizontal-only scrolling.
    pub fn horizontal(self) -> Self {
        self.axis(ScrollAreaAxis::Horizontal)
    }

    /// Enables scrolling on both vertical and horizontal axes.
    pub fn both(self) -> Self {
        self.axis(ScrollAreaAxis::Both)
    }

    /// Sets when scrollbars are shown (`Always`, `Hover`, or `Hidden`).
    pub fn visibility(mut self, visibility: ScrollbarVisibility) -> Self {
        self.visibility = visibility;
        self
    }

    /// Chooses whether scrollbars float over content (`Overlay`) or reserve layout space (`Gutter`).
    pub fn mode(mut self, mode: ScrollbarMode) -> Self {
        self.mode = mode;
        self
    }

    /// Binds an external [`ScrollHandle`] for programmatic scrolling and offset observation.
    pub fn scroll_handle(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }

    /// Expands the scroll area width to fill its parent.
    pub fn w_full(mut self) -> Self {
        self.outer_style = self.outer_style.w_full();
        self
    }

    /// Expands the scroll area height to fill its parent.
    pub fn h_full(mut self) -> Self {
        self.outer_style = self.outer_style.h_full();
        self
    }

    /// Allows the scroll area to grow and shrink as a flexible item in a flex container.
    pub fn flex_1(mut self) -> Self {
        self.outer_style = self.outer_style.flex_1();
        self
    }

    /// Limits the outer scroll area height.
    pub fn max_height(mut self, value: impl Into<Length>) -> Self {
        self.outer_style = self.outer_style.max_h(value);
        self
    }

    /// Limits the outer scroll area width.
    pub fn max_width(mut self, value: impl Into<Length>) -> Self {
        self.outer_style = self.outer_style.max_w(value);
        self
    }

    /// Refines the outer container [`StyleRefinement`] (for layout, sizing, positioning, or clipping).
    pub fn container_style(mut self, f: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.outer_style = f(self.outer_style);
        self
    }

    /// Pushes an instance-level [`ThemeScope`] override.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Overrides the [`ThemeRuntime`] instead of reading it from ancestor `provide_theme`.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Selects a named recipe variant (`"default"`, `"thin"`, `"classic"`).
    pub fn variant(mut self, name: impl Into<String>) -> Self {
        self.variant = Some(name.into());
        self
    }

    /// Applies a semantic control size (`Sm`, `Md`, `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Attaches a live reactive [`StylePatch`] signal layered above static instance overrides.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Overrides the surface material mode.
    pub fn material(mut self, material: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(material);
        self
    }

    /// Validates style patches against the resolved theme and `"scroll_area"` recipe.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "scroll_area",
            SCROLL_AREA_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for ScrollArea {
    type Part = ScrollAreaPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for ScrollArea {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let style_cx = Rc::new(ScrollStyleContext {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: scroll_area_size_patch(self.size),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });

        let handle = self.handle.unwrap_or_default();
        let axis = self.axis;
        let visibility = self.visibility;
        let mode = self.mode;
        let outer_style = self.outer_style;
        let content = self.content;

        // Move `content` into the mounted inner viewport once on initial component mount.
        let mut cell = Some(content);
        component(move |cx| {
            let visual = cx
                .derived({
                    let style_cx = Rc::clone(&style_cx);
                    move |r| compute_scrollbar_visual(r, &style_cx)
                })
                .expect("scroll_area visual");
            let initial = cx.read(visual).expect("scroll_area visual").clone();
            let container_hovered = cx.signal(false);

            let mut viewport = div()
                .flex()
                .flex_col()
                .items_stretch()
                .flex_1()
                .min_w(px(0.0))
                .min_h(px(0.0))
                .pt(Property::from_signal(visual, |v| v.viewport_padding_top))
                .pr(Property::from_signal(visual, |v| v.viewport_padding_right))
                .pb(Property::from_signal(visual, |v| v.viewport_padding_bottom))
                .pl(Property::from_signal(visual, |v| v.viewport_padding_left))
                .track_scroll(&handle);
            viewport = match axis {
                ScrollAreaAxis::Vertical => viewport.overflow_y_scroll(),
                ScrollAreaAxis::Horizontal => viewport.overflow_x_scroll(),
                ScrollAreaAxis::Both => viewport.overflow_scroll(),
            };
            if let Some(child) = cell.take() {
                viewport = viewport.child(child);
            }

            let auto_hide = visibility == ScrollbarVisibility::Hover;
            let reveal = auto_hide.then_some(container_hovered);
            let show_bars = visibility != ScrollbarVisibility::Hidden;

            let mut shell = div()
                .w(Property::from_signal(visual, |v| v.shell_width))
                .h(Property::from_signal(visual, |v| v.shell_height))
                .min_w(Property::from_signal(visual, |v| v.shell_min_width))
                .min_h(Property::from_signal(visual, |v| v.shell_min_height))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.shell_bg.clone())
                }))
                .border(Property::from_signal(visual, |v| v.shell_border_width))
                .border_style(Property::from_signal(visual, |v| v.shell_border_style))
                .border_color(Property::from_signal(visual, |v| v.shell_border_color))
                .rounded(Property::from_signal(visual, |v| v.shell_radius))
                .flex()
                .flex_col()
                .items_stretch();
            if mode == ScrollbarMode::Overlay {
                shell = shell.relative();
            }
            shell.style().refine(&outer_style);
            if auto_hide {
                shell = shell.on_hover(move |entered, cx| cx.set(container_hovered, entered));
            }

            match mode {
                ScrollbarMode::Overlay => {
                    shell = shell.child(viewport);
                    if show_bars {
                        if axis.has_vertical() {
                            let v_bar = build_themed_scrollbar(
                                ThemedScrollbarSource::Vertical(handle.clone()),
                                visual,
                                initial.clone(),
                                auto_hide,
                                reveal,
                                None,
                            )
                            .absolute()
                            .top(px(2.0))
                            .right(px(2.0))
                            .bottom(if axis.has_horizontal() {
                                Property::from_signal(visual, |v| {
                                    Length::from(px(v.track_size.get() + 2.0))
                                })
                            } else {
                                Length::from(px(2.0)).into()
                            });
                            shell = shell.child(v_bar);
                        }
                        if axis.has_horizontal() {
                            let h_bar = build_themed_scrollbar(
                                ThemedScrollbarSource::Horizontal(handle.clone()),
                                visual,
                                initial,
                                auto_hide,
                                reveal,
                                None,
                            )
                            .absolute()
                            .left(px(2.0))
                            .bottom(px(2.0))
                            .right(if axis.has_vertical() {
                                Property::from_signal(visual, |v| {
                                    Length::from(px(v.track_size.get() + 2.0))
                                })
                            } else {
                                Length::from(px(2.0)).into()
                            });
                            shell = shell.child(h_bar);
                        }
                    }
                    shell
                }
                ScrollbarMode::Gutter => {
                    let mut top_row = div()
                        .flex()
                        .flex_row()
                        .items_stretch()
                        .flex_1()
                        .min_w(px(0.0))
                        .min_h(px(0.0))
                        .child(viewport);

                    if show_bars && axis.has_vertical() {
                        top_row = top_row.child(build_themed_scrollbar(
                            ThemedScrollbarSource::Vertical(handle.clone()),
                            visual,
                            initial.clone(),
                            auto_hide,
                            reveal,
                            None,
                        ));
                    }
                    shell = shell.child(top_row);

                    if show_bars && axis.has_horizontal() {
                        let mut bottom_row = div()
                            .flex()
                            .flex_row()
                            .items_stretch()
                            .flex_shrink(0.0)
                            .child(
                                build_themed_scrollbar(
                                    ThemedScrollbarSource::Horizontal(handle.clone()),
                                    visual,
                                    initial,
                                    auto_hide,
                                    reveal,
                                    None,
                                )
                                .flex_1(),
                            );
                        if axis.has_vertical() {
                            bottom_row = bottom_row.child(
                                div()
                                    .w(Property::from_signal(visual, |v| {
                                        Length::from(v.track_size)
                                    }))
                                    .h(Property::from_signal(visual, |v| {
                                        Length::from(v.track_size)
                                    }))
                                    .bg(Property::from_signal(visual, |v| {
                                        Background::Fixed(v.corner_bg.into())
                                    }))
                                    .flex_shrink(0.0),
                            );
                        }
                        shell = shell.child(bottom_row);
                    }
                    shell
                }
            }
        })
    }
}
