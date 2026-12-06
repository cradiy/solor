//! Accessible collapsible [`Disclosure`] panel and [`Accordion`] group widgets.
use std::{cell::RefCell, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, FocusHandle, IntoElement, Length, Pixels, Pressable,
    ReadContext, Render, Rgba, RovingFocus, RovingItem, RovingOrientation, SemanticHandle,
    SharedString, Signal, Styled, Transition, TransitionProperty, div,
    layout::Size,
    px, rgb,
    semantics::{Role, SemanticAction, SemanticActionKind},
    style::{Background, BorderStyle, BoxShadow, Cursor, Display, Property, Transform},
    text,
};

use super::shared::{
    build_resolve_context, build_state_selector, focus_ring, read_dynamic_style,
    resolve_material_mode, resolved_color, resolved_opacity, resolved_px, resolved_shadows,
    validate_component_style,
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{ComputedStyle, MaterialMode, Part, PartName, Recipe, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type OpenChangeCallback = Rc<dyn Fn(bool, &mut Context<'_>) -> Result<()>>;
type AccordionChangeCallback = Rc<dyn Fn(&[SharedString], &mut Context<'_>) -> Result<()>>;

/// Placement of the expand/collapse chevron indicator in a [`Disclosure`] or [`Accordion`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ChevronPlacement {
    /// Place the chevron on the leading edge of the header (rotates `0° -> 90°` by default).
    Leading,
    /// Place the chevron on the trailing edge of the header (rotates `0° -> 180°` by default).
    #[default]
    Trailing,
    /// Omit the chevron indicator entirely.
    None,
}

/// Expansion policy for an [`Accordion`] group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AccordionMode {
    /// Only one item may remain open at a time.
    #[default]
    Single,
    /// Multiple items may be expanded concurrently.
    Multiple,
}

/// Sub-part selectors exposed by [`Disclosure`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisclosurePart {
    /// Interactive header button (`Role::Button`).
    Trigger,
    /// Animated expand/collapse chevron indicator.
    Chevron,
    /// Optional leading icon inside the header.
    Icon,
    /// Header title text.
    Title,
    /// Collapsible region body (`Role::Region`).
    Content,
}

impl Part for DisclosurePart {
    fn name(&self) -> &str {
        match self {
            Self::Trigger => "trigger",
            Self::Chevron => "chevron",
            Self::Icon => "icon",
            Self::Title => "title",
            Self::Content => "content",
        }
    }
}

/// Sub-part selectors exposed by [`Accordion`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AccordionPart {
    /// Per-item wrapper enclosing a header trigger and its collapsible region.
    Item,
    /// Interactive item header button (`Role::Button`).
    Trigger,
    /// Animated expand/collapse chevron indicator.
    Chevron,
    /// Optional leading icon inside each header.
    Icon,
    /// Header title text.
    Title,
    /// Collapsible region body (`Role::Region`).
    Content,
}

impl Part for AccordionPart {
    fn name(&self) -> &str {
        match self {
            Self::Item => "item",
            Self::Trigger => "trigger",
            Self::Chevron => "chevron",
            Self::Icon => "icon",
            Self::Title => "title",
            Self::Content => "content",
        }
    }
}

#[derive(Clone)]
struct ComponentStyleConfig {
    runtime: ThemeRuntime,
    ancestor_scopes: Rc<[ThemeScope]>,
    instance_scopes: Vec<ThemeScope>,
    variant: Option<String>,
    size_layer: Option<StylePatch>,
    instance_patch: StylePatch,
    dynamic_patch: Option<Signal<StylePatch>>,
    material_pref: MaterialPreference,
}

struct StyleResolveContext<'a> {
    recipe: &'a Recipe,
    variant: Option<&'a str>,
    material_mode: MaterialMode,
    extra_layers: &'a [&'a StylePatch],
    top_layer: &'a StylePatch,
    context: &'a ResolveContext<'a>,
}

impl<'a> StyleResolveContext<'a> {
    fn resolve(
        &self,
        states: &crate::style::StateSelector,
        part: Option<&str>,
    ) -> Result<ComputedStyle, StyleError> {
        self.recipe.resolve(
            self.variant,
            self.material_mode,
            self.extra_layers,
            self.top_layer,
            self.context,
            states,
            part,
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ChevronVisual {
    size: Length,
    fg: Rgba,
}

#[derive(Clone, Debug, PartialEq)]
struct DisclosureVisual {
    root_radius: AbsoluteLength,
    root_bg: Fill,
    root_border_width: AbsoluteLength,
    root_border_style: BorderStyle,
    root_border_color: Rgba,
    root_gap: AbsoluteLength,
    root_shadows: Rc<[BoxShadow]>,

    trigger_height: Length,
    trigger_padding_x: AbsoluteLength,
    trigger_gap: AbsoluteLength,
    trigger_radius: AbsoluteLength,
    trigger_bg: Fill,
    trigger_fg: Rgba,
    trigger_opacity: f32,
    trigger_cursor: Cursor,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    touch_min_target: Pixels,

    chevron_size: Length,
    chevron_fg: Rgba,
    icon_size: Length,
    icon_fg: Rgba,

    title_fg: Rgba,
    title_font_size: AbsoluteLength,
    title_font_weight: u16,

    content_padding_x: AbsoluteLength,
    content_padding_y: AbsoluteLength,
    content_bg: Fill,
    content_divider_color: Rgba,
    content_fg: Rgba,
    content_font_size: AbsoluteLength,
    animations_enabled: bool,
}

impl DisclosureVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            root_radius: px(8.0).into(),
            root_bg: Fill::Solid(rgb(0xffffff)),
            root_border_width: px(1.0).into(),
            root_border_style: BorderStyle::Solid,
            root_border_color: rgb(0xd9d9d9),
            root_gap: px(0.0).into(),
            root_shadows: Rc::from([]),

            trigger_height: px(40.0).into(),
            trigger_padding_x: px(12.0).into(),
            trigger_gap: px(8.0).into(),
            trigger_radius: px(8.0).into(),
            trigger_bg: Fill::Solid(transparent),
            trigger_fg: rgb(0x202126),
            trigger_opacity: 1.0,
            trigger_cursor: Cursor::Pointer,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: transparent,
            touch_min_target: px(44.0),

            chevron_size: px(16.0).into(),
            chevron_fg: rgb(0x626c7b),
            icon_size: px(16.0).into(),
            icon_fg: rgb(0x505866),

            title_fg: rgb(0x202126),
            title_font_size: px(14.0).into(),
            title_font_weight: 500,

            content_padding_x: px(12.0).into(),
            content_padding_y: px(12.0).into(),
            content_bg: Fill::Solid(transparent),
            content_divider_color: rgb(0xe7e9ee),
            content_fg: rgb(0x505866),
            content_font_size: px(14.0).into(),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct AccordionRootVisual {
    gap: AbsoluteLength,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
}

impl AccordionRootVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            gap: px(0.0).into(),
            radius: px(0.0).into(),
            bg: Fill::Solid(transparent),
            border_width: px(0.0).into(),
            border_style: BorderStyle::None,
            border_color: transparent,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct AccordionItemVisual {
    item_radius: AbsoluteLength,
    item_bg: Fill,
    item_border_width: AbsoluteLength,
    item_border_style: BorderStyle,
    item_border_color: Rgba,
    item_divider_width: AbsoluteLength,
    item_shadows: Rc<[BoxShadow]>,

    trigger_height: Length,
    trigger_padding_x: AbsoluteLength,
    trigger_gap: AbsoluteLength,
    trigger_radius: AbsoluteLength,
    trigger_bg: Fill,
    trigger_fg: Rgba,
    trigger_opacity: f32,
    trigger_cursor: Cursor,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
    touch_min_target: Pixels,

    chevron_size: Length,
    chevron_fg: Rgba,
    icon_size: Length,
    icon_fg: Rgba,

    title_fg: Rgba,
    title_font_size: AbsoluteLength,
    title_font_weight: u16,

    content_padding_x: AbsoluteLength,
    content_padding_y: AbsoluteLength,
    content_bg: Fill,
    content_fg: Rgba,
    content_font_size: AbsoluteLength,
    animations_enabled: bool,
}

impl AccordionItemVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            item_radius: px(0.0).into(),
            item_bg: Fill::Solid(transparent),
            item_border_width: px(0.0).into(),
            item_border_style: BorderStyle::None,
            item_border_color: rgb(0xe7e9ee),
            item_divider_width: px(1.0).into(),
            item_shadows: Rc::from([]),

            trigger_height: px(44.0).into(),
            trigger_padding_x: px(16.0).into(),
            trigger_gap: px(10.0).into(),
            trigger_radius: px(0.0).into(),
            trigger_bg: Fill::Solid(transparent),
            trigger_fg: rgb(0x202126),
            trigger_opacity: 1.0,
            trigger_cursor: Cursor::Pointer,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: transparent,
            touch_min_target: px(44.0),

            chevron_size: px(16.0).into(),
            chevron_fg: rgb(0x626c7b),
            icon_size: px(16.0).into(),
            icon_fg: rgb(0x505866),

            title_fg: rgb(0x202126),
            title_font_size: px(14.0).into(),
            title_font_weight: 500,

            content_padding_x: px(16.0).into(),
            content_padding_y: px(12.0).into(),
            content_bg: Fill::Solid(transparent),
            content_fg: rgb(0x505866),
            content_font_size: px(14.0).into(),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct ChevronAnimState {
    from: f32,
    target: f32,
    start: Option<Duration>,
}

fn fill_from_computed(style: &ComputedStyle, fallback: Rgba) -> Fill {
    if let Some(grad) = &style.background_gradient {
        Fill::Gradient(grad.to_solor(0.0))
    } else {
        Fill::Solid(resolved_color(&style.background, fallback))
    }
}

fn disclosure_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(32.0)).px(px(10.0)).gap(px(6.0)).text_size(px(13.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("icon".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("title".into()), |s| s.text_size(px(13.0)))
                .part(PartName("content".into()), |s| {
                    s.p(px(10.0)).text_size(px(13.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(50.0)).px(px(18.0)).gap(px(10.0)).text_size(px(15.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("icon".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("title".into()), |s| s.text_size(px(15.0)))
                .part(PartName("content".into()), |s| {
                    s.p(px(16.0)).text_size(px(15.0))
                }),
        ),
    }
}

fn accordion_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(34.0)).px(px(12.0)).gap(px(8.0)).text_size(px(13.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("icon".into()), |s| s.w(px(14.0)).h(px(14.0)))
                .part(PartName("title".into()), |s| s.text_size(px(13.0)))
                .part(PartName("content".into()), |s| {
                    s.px(px(12.0)).py(px(8.0)).text_size(px(13.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .part(PartName("trigger".into()), |s| {
                    s.h(px(52.0)).px(px(20.0)).gap(px(12.0)).text_size(px(15.0))
                })
                .part(PartName("chevron".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("icon".into()), |s| s.w(px(18.0)).h(px(18.0)))
                .part(PartName("title".into()), |s| s.text_size(px(15.0)))
                .part(PartName("content".into()), |s| {
                    s.px(px(20.0)).py(px(14.0)).text_size(px(15.0))
                }),
        ),
    }
}

fn with_component_resolve<T>(
    r: &ReadContext<'_>,
    cfg: &ComponentStyleConfig,
    recipe_name: &str,
    part_names: &[&str],
    build: impl FnOnce(&StyleResolveContext<'_>, bool) -> Result<T, StyleError>,
) -> anyhow::Result<Option<T>> {
    let state = r.read(cfg.runtime.state_signal())?;
    let material_mode = resolve_material_mode(r, cfg.runtime, cfg.material_pref)?;
    let dynamic_style = read_dynamic_style(r, cfg.dynamic_patch)?;

    let res = (|| -> Result<T, StyleError> {
        let recipe = state.styles.recipe(recipe_name)?;
        if recipe
            .parts
            .iter()
            .any(|part| !part_names.contains(&part.as_str()))
        {
            return Err(StyleError::new(
                format!("{recipe_name}.parts"),
                format!("unsupported {recipe_name} part"),
            ));
        }

        let context = build_resolve_context(state, &cfg.ancestor_scopes, &cfg.instance_scopes)?;
        validate_component_style(
            &context,
            &state.styles,
            recipe_name,
            part_names,
            &[],
            &cfg.instance_patch,
            cfg.variant.as_deref(),
        )?;
        if let Some(dynamic) = &dynamic_style {
            dynamic.validate(&context, part_names)?;
        }

        let mut extra_layers: Vec<&StylePatch> = Vec::with_capacity(2);
        if let Some(size) = &cfg.size_layer {
            extra_layers.push(size);
        }
        let top_layer = if let Some(dynamic) = &dynamic_style {
            extra_layers.push(&cfg.instance_patch);
            dynamic
        } else {
            &cfg.instance_patch
        };

        let resolver = StyleResolveContext {
            recipe,
            variant: cfg.variant.as_deref(),
            material_mode,
            extra_layers: &extra_layers,
            top_layer,
            context: &context,
        };
        build(&resolver, state.reduced_motion)
    })();

    match res {
        Ok(value) => Ok(Some(value)),
        Err(err) => {
            log::warn!("{recipe_name} style error: {err}");
            Ok(None)
        }
    }
}

fn compute_disclosure_visual(
    r: &ReadContext<'_>,
    cfg: &ComponentStyleConfig,
    state_signals: (Signal<bool>, Signal<bool>, Signal<bool>, Signal<bool>),
    disabled_sig: Signal<bool>,
    transition_duration: Duration,
) -> anyhow::Result<DisclosureVisual> {
    let (is_open_sig, hovered_sig, pressed_sig, focus_visible_sig) = state_signals;
    let is_open = *r.read(is_open_sig)?;
    let is_disabled = *r.read(disabled_sig)?;
    let is_hovered = *r.read(hovered_sig)?;
    let is_pressed = *r.read(pressed_sig)?;
    let is_focus_visible = *r.read(focus_visible_sig)?;

    let resolved = with_component_resolve(
        r,
        cfg,
        "disclosure",
        &["trigger", "chevron", "icon", "title", "content"],
        |resolver, reduced_motion| {
            let neutral = build_state_selector(is_disabled, false, false, false, false, false);
            let interactive = build_state_selector(
                is_disabled,
                is_hovered,
                is_pressed,
                is_focus_visible,
                is_open,
                false,
            );

            let root = resolver.resolve(&neutral, None)?;
            let trigger = resolver.resolve(&interactive, Some("trigger"))?;
            let chevron = resolver.resolve(&interactive, Some("chevron"))?;
            let icon = resolver.resolve(&interactive, Some("icon"))?;
            let title = resolver.resolve(&interactive, Some("title"))?;
            let content = resolver.resolve(&neutral, Some("content"))?;

            let transparent = Rgba::new(0, 0, 0, 0);
            let root_fg = resolved_color(&root.foreground, rgb(0x202126));
            let trigger_fg = resolved_color(&trigger.foreground, root_fg);
            let (outline_style, outline_width, outline_offset, outline_color) =
                focus_ring(is_focus_visible, is_disabled, &trigger.focus_ring_color);

            Ok(DisclosureVisual {
                root_radius: resolved_px(&root.radius, 8.0).into(),
                root_bg: fill_from_computed(&root, rgb(0xffffff)),
                root_border_width: resolved_px(&root.border_width, 1.0).into(),
                root_border_style: root.border_style.unwrap_or(BorderStyle::Solid),
                root_border_color: resolved_color(&root.border_color, rgb(0xd9d9d9)),
                root_gap: resolved_px(&root.gap, 0.0).into(),
                root_shadows: resolved_shadows(&root.shadows),

                trigger_height: resolved_px(&trigger.height, 40.0).into(),
                trigger_padding_x: resolved_px(&trigger.padding_left, 12.0).into(),
                trigger_gap: resolved_px(&trigger.gap, 8.0).into(),
                trigger_radius: resolved_px(&trigger.radius, 8.0).into(),
                trigger_bg: fill_from_computed(&trigger, transparent),
                trigger_fg,
                trigger_opacity: resolved_opacity(
                    &trigger.opacity,
                    if is_disabled { 0.45 } else { 1.0 },
                ),
                trigger_cursor: if is_disabled {
                    Cursor::NotAllowed
                } else {
                    Cursor::Pointer
                },
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
                touch_min_target: px(44.0),

                chevron_size: resolved_px(&chevron.width, 16.0).into(),
                chevron_fg: resolved_color(&chevron.foreground, rgb(0x626c7b)),
                icon_size: resolved_px(&icon.width, 16.0).into(),
                icon_fg: resolved_color(&icon.foreground, rgb(0x505866)),

                title_fg: resolved_color(&title.foreground, trigger_fg),
                title_font_size: resolved_px(&title.font_size, 14.0).into(),
                title_font_weight: title.font_weight.unwrap_or(500),

                content_padding_x: resolved_px(&content.padding_left, 12.0).into(),
                content_padding_y: resolved_px(&content.padding_top, 12.0).into(),
                content_bg: fill_from_computed(&content, transparent),
                content_divider_color: resolved_color(&content.border_color, rgb(0xe7e9ee)),
                content_fg: resolved_color(&content.foreground, rgb(0x505866)),
                content_font_size: resolved_px(&content.font_size, 14.0).into(),
                animations_enabled: !reduced_motion && !transition_duration.is_zero(),
            })
        },
    )?;

    Ok(resolved.unwrap_or_else(DisclosureVisual::error_fallback))
}

fn compute_accordion_root_visual(
    r: &ReadContext<'_>,
    cfg: &ComponentStyleConfig,
) -> anyhow::Result<AccordionRootVisual> {
    let resolved = with_component_resolve(
        r,
        cfg,
        "accordion",
        &["item", "trigger", "chevron", "icon", "title", "content"],
        |resolver, _| {
            let neutral = build_state_selector(false, false, false, false, false, false);
            let root = resolver.resolve(&neutral, None)?;
            let transparent = Rgba::new(0, 0, 0, 0);
            let border_width = resolved_px(&root.border_width, 0.0);
            Ok(AccordionRootVisual {
                gap: resolved_px(&root.gap, 0.0).into(),
                radius: resolved_px(&root.radius, 0.0).into(),
                bg: fill_from_computed(&root, transparent),
                border_width: border_width.into(),
                border_style: if border_width.get() > 0.0 {
                    root.border_style.unwrap_or(BorderStyle::Solid)
                } else {
                    BorderStyle::None
                },
                border_color: resolved_color(&root.border_color, transparent),
            })
        },
    )?;

    Ok(resolved.unwrap_or_else(AccordionRootVisual::error_fallback))
}

fn compute_accordion_item_visual(
    r: &ReadContext<'_>,
    cfg: &ComponentStyleConfig,
    state_signals: (Signal<bool>, Signal<bool>, Signal<bool>, Signal<bool>),
    disabled_sig: Signal<bool>,
    transition_duration: Duration,
) -> anyhow::Result<AccordionItemVisual> {
    let (is_open_sig, hovered_sig, pressed_sig, focus_visible_sig) = state_signals;
    let is_open = *r.read(is_open_sig)?;
    let is_disabled = *r.read(disabled_sig)?;
    let is_hovered = *r.read(hovered_sig)?;
    let is_pressed = *r.read(pressed_sig)?;
    let is_focus_visible = *r.read(focus_visible_sig)?;

    let resolved = with_component_resolve(
        r,
        cfg,
        "accordion",
        &["item", "trigger", "chevron", "icon", "title", "content"],
        |resolver, reduced_motion| {
            let neutral = build_state_selector(is_disabled, false, false, false, is_open, false);
            let interactive = build_state_selector(
                is_disabled,
                is_hovered,
                is_pressed,
                is_focus_visible,
                is_open,
                false,
            );

            let root = resolver.resolve(&neutral, None)?;
            let item = resolver.resolve(&neutral, Some("item"))?;
            let trigger = resolver.resolve(&interactive, Some("trigger"))?;
            let chevron = resolver.resolve(&interactive, Some("chevron"))?;
            let icon = resolver.resolve(&interactive, Some("icon"))?;
            let title = resolver.resolve(&interactive, Some("title"))?;
            let content = resolver.resolve(&neutral, Some("content"))?;

            let transparent = Rgba::new(0, 0, 0, 0);
            let root_fg = resolved_color(&root.foreground, rgb(0x202126));
            let trigger_fg = resolved_color(&trigger.foreground, root_fg);
            let (outline_style, outline_width, outline_offset, outline_color) =
                focus_ring(is_focus_visible, is_disabled, &trigger.focus_ring_color);
            let item_bw = resolved_px(&item.border_width, 0.0);
            let item_border_color = resolved_color(&item.border_color, rgb(0xe7e9ee));
            let item_divider_width: AbsoluteLength =
                if item_bw.get() <= 0.0 && item_border_color.alpha > 0 {
                    px(1.0).into()
                } else {
                    px(0.0).into()
                };

            Ok(AccordionItemVisual {
                item_radius: resolved_px(&item.radius, 0.0).into(),
                item_bg: fill_from_computed(&item, transparent),
                item_border_width: item_bw.into(),
                item_border_style: if item_bw.get() > 0.0 {
                    item.border_style.unwrap_or(BorderStyle::Solid)
                } else {
                    BorderStyle::None
                },
                item_border_color,
                item_divider_width,
                item_shadows: resolved_shadows(&item.shadows),

                trigger_height: resolved_px(&trigger.height, 44.0).into(),
                trigger_padding_x: resolved_px(&trigger.padding_left, 16.0).into(),
                trigger_gap: resolved_px(&trigger.gap, 10.0).into(),
                trigger_radius: resolved_px(&trigger.radius, 0.0).into(),
                trigger_bg: fill_from_computed(&trigger, transparent),
                trigger_fg,
                trigger_opacity: resolved_opacity(
                    &trigger.opacity,
                    if is_disabled { 0.45 } else { 1.0 },
                ),
                trigger_cursor: if is_disabled {
                    Cursor::NotAllowed
                } else {
                    Cursor::Pointer
                },
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
                touch_min_target: px(44.0),

                chevron_size: resolved_px(&chevron.width, 16.0).into(),
                chevron_fg: resolved_color(&chevron.foreground, rgb(0x626c7b)),
                icon_size: resolved_px(&icon.width, 16.0).into(),
                icon_fg: resolved_color(&icon.foreground, rgb(0x505866)),

                title_fg: resolved_color(&title.foreground, trigger_fg),
                title_font_size: resolved_px(&title.font_size, 14.0).into(),
                title_font_weight: title.font_weight.unwrap_or(500),

                content_padding_x: resolved_px(&content.padding_left, 16.0).into(),
                content_padding_y: resolved_px(&content.padding_top, 12.0).into(),
                content_bg: fill_from_computed(&content, transparent),
                content_fg: resolved_color(&content.foreground, rgb(0x505866)),
                content_font_size: resolved_px(&content.font_size, 14.0).into(),
                animations_enabled: !reduced_motion && !transition_duration.is_zero(),
            })
        },
    )?;

    Ok(resolved.unwrap_or_else(AccordionItemVisual::error_fallback))
}

fn default_chevron_spec(
    placement: ChevronPlacement,
    custom_icon: Option<&IconSource>,
    icons: &WidgetIcons,
) -> Option<(IconSource, f32)> {
    match placement {
        ChevronPlacement::None => None,
        ChevronPlacement::Leading => Some((
            custom_icon
                .cloned()
                .unwrap_or_else(|| icons.resolve(BuiltinIcon::ChevronRight)),
            90.0,
        )),
        ChevronPlacement::Trailing => Some((
            custom_icon
                .cloned()
                .unwrap_or_else(|| icons.resolve(BuiltinIcon::ChevronDown)),
            180.0,
        )),
    }
}

fn chevron_transform_for_progress(progress: f32, max_angle_deg: f32) -> Rc<[Transform]> {
    let deg = progress.clamp(0.0, 1.0) * max_angle_deg;
    if deg.abs() > 1e-3 {
        Rc::from([Transform::RotateDegrees(deg)])
    } else {
        Rc::from([])
    }
}

fn step_chevron_frame(
    now: Duration,
    is_open: bool,
    anim_pos: Signal<f32>,
    anim_state: &RefCell<ChevronAnimState>,
    duration: Duration,
    cx: &mut Context<'_>,
) -> Result<()> {
    let target = if is_open { 1.0_f32 } else { 0.0_f32 };
    let current = *cx.read(anim_pos)?;
    let mut state = anim_state.borrow_mut();
    if (state.target - target).abs() > 1e-4 || state.start.is_none() {
        state.from = current;
        state.target = target;
        state.start = Some(now);
    }
    let start = state.start.unwrap_or(now);
    let duration_secs = duration.as_secs_f32();
    if duration_secs <= 0.0 {
        state.start = None;
        return cx.set(anim_pos, target);
    }
    let raw_t = (now.saturating_sub(start).as_secs_f32() / duration_secs).clamp(0.0, 1.0);
    let eased = 1.0 - (1.0 - raw_t) * (1.0 - raw_t);
    let next = state.from + (target - state.from) * eased;
    if raw_t >= 1.0 {
        state.start = None;
        cx.set(anim_pos, target)
    } else {
        cx.set(anim_pos, next)
    }
}

fn render_chevron_badge(
    icon: IconSource,
    max_angle_deg: f32,
    chevron_visual: Signal<ChevronVisual>,
    is_open: Signal<bool>,
    animations_enabled: Signal<bool>,
    transition_duration: Duration,
    cx: &mut Context<'_>,
) -> solor::Div {
    let initially_open = *cx.read(is_open).unwrap_or(&false);
    let anim_pos = cx.signal(if initially_open { 1.0_f32 } else { 0.0_f32 });
    let anim_state = Rc::new(RefCell::new(ChevronAnimState::default()));

    let anim_needs_tick = cx
        .derived(move |r| {
            if !*r.read(animations_enabled)? {
                return Ok(false);
            }
            let target = if *r.read(is_open)? { 1.0 } else { 0.0 };
            Ok((*r.read(anim_pos)? - target).abs() > 1e-3)
        })
        .expect("chevron anim tick signal");

    let transforms = cx
        .derived(move |r| {
            let progress = if *r.read(animations_enabled)? {
                *r.read(anim_pos)?
            } else if *r.read(is_open)? {
                1.0
            } else {
                0.0
            };
            Ok(chevron_transform_for_progress(progress, max_angle_deg))
        })
        .expect("chevron transforms signal");

    let chevron_fg = cx
        .derived(move |r| Ok(r.read(chevron_visual)?.fg))
        .expect("chevron fg signal");
    let icon_cx = IconContext {
        size: Property::from_signal(chevron_visual, |v| v.size),
        color: chevron_fg,
    };

    div()
        .w(Property::from_signal(chevron_visual, |v| v.size))
        .h(Property::from_signal(chevron_visual, |v| v.size))
        .flex()
        .flex_shrink(0.0)
        .items_center()
        .justify_center()
        .transform(Property::from_signal(transforms, |t| t.clone()))
        .on_frame_when(anim_needs_tick, move |now, cx| {
            let open = *cx.read(is_open)?;
            step_chevron_frame(now, open, anim_pos, &anim_state, transition_duration, cx)
        })
        .child(icon.render(&icon_cx, cx))
}

fn attach_expand_collapse_semantics(
    trigger: solor::Div,
    is_open: Signal<bool>,
    disabled_sig: Signal<bool>,
    trigger_sem: SemanticHandle,
    content_sem: SemanticHandle,
    set_open: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
) -> solor::Div {
    trigger
        .role(Role::Button)
        .expanded(Property::from_signal(is_open, |&v| v))
        .track_semantics(trigger_sem)
        .controls(content_sem)
        .semantic_actions([
            SemanticActionKind::Click,
            SemanticActionKind::Expand,
            SemanticActionKind::Collapse,
        ])
        .on_semantic_action(move |action, cx| {
            if *cx.read(disabled_sig)? {
                return Ok(false);
            }
            match action {
                SemanticAction::Expand => {
                    set_open(true, cx)?;
                    Ok(true)
                }
                SemanticAction::Collapse => {
                    set_open(false, cx)?;
                    Ok(true)
                }
                _ => Ok(false),
            }
        })
}

fn timing_for_runtime(runtime: ThemeRuntime, duration: Duration, cx: &Context<'_>) -> Transition {
    let reduced = cx
        .read(runtime.state_signal())
        .map(|s| s.reduced_motion)
        .unwrap_or(false);
    let effective = if reduced { Duration::ZERO } else { duration };
    Transition::new(effective).ease_out()
}

fn apply_accordion_toggle(
    current: &[SharedString],
    value: &SharedString,
    desired: Option<bool>,
    mode: AccordionMode,
    collapsible: bool,
) -> Option<Vec<SharedString>> {
    let is_open = current.iter().any(|v| v == value);
    let target_open = desired.unwrap_or(!is_open);
    if target_open == is_open {
        return None;
    }

    if target_open {
        return Some(match mode {
            AccordionMode::Single => vec![value.clone()],
            AccordionMode::Multiple => {
                let mut next = current.to_vec();
                next.push(value.clone());
                next
            }
        });
    }

    if !collapsible && current.len() <= 1 {
        return None;
    }

    Some(
        current
            .iter()
            .filter(|v| *v != value)
            .cloned()
            .collect::<Vec<_>>(),
    )
}

fn normalize_uncontrolled_expanded(
    defaults: Vec<SharedString>,
    items: &[AccordionItem],
    disabled_flags: &[bool],
    mode: AccordionMode,
    collapsible: bool,
) -> Vec<SharedString> {
    let mut out = Vec::new();
    for val in defaults {
        if out.iter().any(|existing| existing == &val) {
            continue;
        }
        if let Some(pos) = items.iter().position(|item| item.value == val)
            && !disabled_flags.get(pos).copied().unwrap_or(false)
        {
            out.push(val);
            if mode == AccordionMode::Single {
                break;
            }
        }
    }

    if !collapsible
        && out.is_empty()
        && let Some(first_enabled) = items
            .iter()
            .enumerate()
            .find(|(idx, _)| !disabled_flags.get(*idx).copied().unwrap_or(false))
            .map(|(_, item)| item.value.clone())
    {
        out.push(first_enabled);
    }

    out
}

/// Standalone collapsible header and content region with animated chevron indicator.
pub struct Disclosure {
    title: Property<SharedString>,
    content: AnyElement,
    default_open: bool,
    open: Option<Signal<bool>>,
    on_open_change: Option<OpenChangeCallback>,
    disabled: Property<bool>,
    icon: Option<IconSource>,
    chevron_icon: Option<IconSource>,
    chevron_placement: ChevronPlacement,
    extra: Option<AnyElement>,
    variant: Option<String>,
    size: Option<ControlSize>,
    focus_handle: Option<FocusHandle>,
    accessible_label: Option<Property<SharedString>>,
    transition_duration: Duration,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Disclosure {
    /// Creates a disclosure widget displaying `title` above collapsible `content`.
    pub fn new(title: impl Into<Property<SharedString>>, content: impl IntoElement) -> Self {
        Self {
            title: title.into(),
            content: content.into_element(),
            default_open: false,
            open: None,
            on_open_change: None,
            disabled: false.into(),
            icon: None,
            chevron_icon: None,
            chevron_placement: ChevronPlacement::Leading,
            extra: None,
            variant: None,
            size: None,
            focus_handle: None,
            accessible_label: None,
            transition_duration: Duration::from_millis(160),
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Sets the initial open state when uncontrolled (default: `false`).
    pub fn default_open(mut self, open: bool) -> Self {
        self.default_open = open;
        self
    }

    /// Binds a controlled/two-way `Signal<bool>` tracking whether the disclosure is open.
    pub fn open(mut self, open: Signal<bool>) -> Self {
        self.open = Some(open);
        self
    }

    /// Registers a callback invoked when user interaction toggles open state.
    pub fn on_open_change(
        mut self,
        handler: impl Fn(bool, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_open_change = Some(Rc::new(handler));
        self
    }

    /// Disables user interaction when `true`.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Places a leading icon before [`Self::title`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Overrides the chevron indicator icon.
    pub fn chevron_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_icon = Some(icon.into());
        self
    }

    /// Selects chevron placement (`Leading` by default on [`Disclosure`]).
    pub fn chevron_placement(mut self, placement: ChevronPlacement) -> Self {
        self.chevron_placement = placement;
        self
    }

    /// Places a trailing header accessory element (such as a badge or metadata label).
    pub fn extra(mut self, extra: impl IntoElement) -> Self {
        self.extra = Some(extra.into_element());
        self
    }

    /// Selects a named recipe variant (`"default"`, `"ghost"`, or `"card"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Attaches an explicit [`FocusHandle`] to the disclosure trigger button.
    pub fn focus_handle(mut self, handle: FocusHandle) -> Self {
        self.focus_handle = Some(handle);
        self
    }

    /// Overrides the accessible label exposed on the trigger button.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets the transition and chevron rotation duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this disclosure to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Applies an instance-level theme scope stack entry.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Binds an explicit [`ThemeRuntime`] instead of looking up the context runtime.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Binds a reactive instance-level [`StylePatch`] signal.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }
}

impl WidgetStyled for Disclosure {
    type Part = DisclosurePart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Disclosure {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let icons = resolve_icons(cx, &WidgetIcons::default());
        let cfg = Rc::new(ComponentStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(disclosure_size_patch),
            instance_patch: self.style,
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });

        let open_sig = self.open.unwrap_or_else(|| cx.signal(self.default_open));
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);

        let disabled_prop = self.disabled;
        let disabled_sig = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("disclosure disabled signal");

        let transition_duration = self.transition_duration;
        let visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                move |r| {
                    compute_disclosure_visual(
                        r,
                        &cfg,
                        (open_sig, hovered, pressed, focus_visible),
                        disabled_sig,
                        transition_duration,
                    )
                }
            })
            .expect("disclosure visual signal");

        let initial_touch = cx
            .read(visual)
            .map(|v| v.touch_min_target)
            .unwrap_or_else(|_| px(44.0));
        let timing = timing_for_runtime(runtime, transition_duration, cx);

        let animations_enabled = cx
            .derived(move |r| Ok(r.read(visual)?.animations_enabled))
            .expect("disclosure animations_enabled");
        let chevron_visual = cx
            .derived(move |r| {
                let v = r.read(visual)?;
                Ok(ChevronVisual {
                    size: v.chevron_size,
                    fg: v.chevron_fg,
                })
            })
            .expect("disclosure chevron visual");

        let on_open_change = self.on_open_change;
        let set_open: OpenChangeCallback = Rc::new(move |next: bool, cx: &mut Context<'_>| {
            if *cx.read(disabled_sig)? {
                return Ok(());
            }
            let cur = *cx.read(open_sig)?;
            if cur != next {
                cx.set(open_sig, next)?;
                if let Some(cb) = &on_open_change {
                    cb(next, cx)?;
                }
            }
            Ok(())
        });

        let trigger_sem = SemanticHandle::new();
        let content_sem = SemanticHandle::new();
        let trigger_label = self.accessible_label.unwrap_or_else(|| self.title.clone());

        let press_behavior = Pressable::new({
            let set_open = Rc::clone(&set_open);
            move |cx| {
                let next = !*cx.read(open_sig)?;
                set_open(next, cx)
            }
        })
        .pressed_signal(pressed);

        let chevron_node =
            default_chevron_spec(self.chevron_placement, self.chevron_icon.as_ref(), &icons).map(
                |(chevron_icon, max_deg)| {
                    render_chevron_badge(
                        chevron_icon,
                        max_deg,
                        chevron_visual,
                        open_sig,
                        animations_enabled,
                        transition_duration,
                        cx,
                    )
                },
            );

        let mut trigger = div()
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .min_h(Property::from_signal(visual, |v| v.trigger_height))
            .pl(Property::from_signal(visual, |v| v.trigger_padding_x))
            .pr(Property::from_signal(visual, |v| v.trigger_padding_x))
            .gap(Property::from_signal(visual, |v| v.trigger_gap))
            .rounded(Property::from_signal(visual, |v| v.trigger_radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.trigger_bg.clone())
            }))
            .opacity(Property::from_signal(visual, |v| v.trigger_opacity))
            .cursor(Property::from_signal(visual, |v| v.trigger_cursor))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::BackgroundColor,
                    TransitionProperty::Opacity,
                ],
                timing,
            )
            .touch_min_size(Size {
                width: initial_touch,
                height: initial_touch,
            })
            .disabled(disabled_prop)
            .label(trigger_label)
            .pressable(press_behavior)
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .on_blur(move |cx| cx.set(focus_visible, false));

        if let Some(handle) = self.focus_handle {
            trigger = trigger.track_focus(handle);
        }

        trigger = attach_expand_collapse_semantics(
            trigger,
            open_sig,
            disabled_sig,
            trigger_sem,
            content_sem,
            move |next, cx| set_open(next, cx),
        );

        let mut leading_chevron = None;
        let mut trailing_chevron = None;
        match self.chevron_placement {
            ChevronPlacement::Leading => leading_chevron = chevron_node,
            ChevronPlacement::Trailing => trailing_chevron = chevron_node,
            ChevronPlacement::None => {}
        }

        if let Some(chev) = leading_chevron {
            trigger = trigger.child(chev);
        }

        if let Some(icon) = self.icon {
            let icon_fg = cx
                .derived(move |r| Ok(r.read(visual)?.icon_fg))
                .expect("disclosure icon_fg");
            let icon_cx = IconContext {
                size: Property::from_signal(visual, |v| v.icon_size),
                color: icon_fg,
            };
            trigger = trigger.child(icon.render(&icon_cx, cx));
        }

        trigger = trigger.child(
            div().flex_1().min_w(px(0.0)).child(
                text(self.title)
                    .text_color(Property::from_signal(visual, |v| v.title_fg))
                    .text_size(Property::from_signal(visual, |v| v.title_font_size))
                    .font_weight(Property::from_signal(visual, |v| v.title_font_weight)),
            ),
        );

        if let Some(extra) = self.extra {
            trigger = trigger.child(extra);
        }
        if let Some(chev) = trailing_chevron {
            trigger = trigger.child(chev);
        }

        let content_border_w = cx
            .derived(move |r| {
                let c = r.read(visual)?.content_divider_color;
                Ok(AbsoluteLength::from(if c.alpha > 0 {
                    px(1.0)
                } else {
                    px(0.0)
                }))
            })
            .expect("disclosure content divider width");

        let region = div()
            .w_full()
            .flex_col()
            .items_stretch()
            .display(Property::from_signal(open_sig, |&open| {
                if open { Display::Flex } else { Display::None }
            }))
            .border_t(Property::from_signal(content_border_w, |&w| w))
            .border_top_style(BorderStyle::Solid)
            .border_top_color(Property::from_signal(visual, |v| v.content_divider_color))
            .pl(Property::from_signal(visual, |v| v.content_padding_x))
            .pr(Property::from_signal(visual, |v| v.content_padding_x))
            .pt(Property::from_signal(visual, |v| v.content_padding_y))
            .pb(Property::from_signal(visual, |v| v.content_padding_y))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.content_bg.clone())
            }))
            .text_color(Property::from_signal(visual, |v| v.content_fg))
            .text_size(Property::from_signal(visual, |v| v.content_font_size))
            .role(Role::Region)
            .track_semantics(content_sem)
            .labelled_by(trigger_sem)
            .child(self.content);

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .gap(Property::from_signal(visual, |v| v.root_gap))
            .rounded(Property::from_signal(visual, |v| v.root_radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.root_bg.clone())
            }))
            .border(Property::from_signal(visual, |v| v.root_border_width))
            .border_style(Property::from_signal(visual, |v| v.root_border_style))
            .border_color(Property::from_signal(visual, |v| v.root_border_color))
            .shadow(Property::from_signal(visual, |v| v.root_shadows.clone()))
            .child(trigger)
            .child(region)
    }
}

/// Single collapsible section belonging to an [`Accordion`].
pub struct AccordionItem {
    /// Unique identifier included in [`Accordion`]'s expanded values list.
    pub value: SharedString,
    /// Primary title displayed inside the item header trigger.
    pub title: Property<SharedString>,
    /// Optional secondary subtitle displayed beneath [`Self::title`].
    pub subtitle: Option<Property<SharedString>>,
    /// Optional leading icon displayed before the header text.
    pub icon: Option<IconSource>,
    /// Disables user interaction and roving focus stops on this item.
    pub disabled: Property<bool>,
    extra: Option<AnyElement>,
    content: AnyElement,
}

impl AccordionItem {
    /// Creates an enabled accordion section identified by `value`.
    pub fn new(
        value: impl Into<SharedString>,
        title: impl Into<Property<SharedString>>,
        content: impl IntoElement,
    ) -> Self {
        Self {
            value: value.into(),
            title: title.into(),
            subtitle: None,
            icon: None,
            disabled: false.into(),
            extra: None,
            content: content.into_element(),
        }
    }

    /// Displays secondary descriptive text beneath [`Self::title`].
    pub fn subtitle(mut self, subtitle: impl Into<Property<SharedString>>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    /// Places a leading icon before [`Self::title`].
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Marks this individual section as disabled.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Places a trailing header accessory element (such as a badge or count).
    pub fn extra(mut self, extra: impl IntoElement) -> Self {
        self.extra = Some(extra.into_element());
        self
    }
}

/// Vertical stack of collapsible [`AccordionItem`] sections with roving keyboard focus.
pub struct Accordion {
    items: Vec<AccordionItem>,
    mode: AccordionMode,
    collapsible: bool,
    default_expanded: Vec<SharedString>,
    expanded_values: Option<Signal<Vec<SharedString>>>,
    on_change: Option<AccordionChangeCallback>,
    chevron_placement: ChevronPlacement,
    chevron_icon: Option<IconSource>,
    variant: Option<String>,
    size: Option<ControlSize>,
    focus_handles: Vec<Option<FocusHandle>>,
    accessible_label: Option<Property<SharedString>>,
    transition_duration: Duration,
    material: MaterialPreference,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
}

impl Accordion {
    /// Creates a vertical accordion displaying `items`.
    pub fn new(items: impl IntoIterator<Item = AccordionItem>) -> Self {
        let items: Vec<AccordionItem> = items.into_iter().collect();
        let focus_handles = vec![None; items.len()];
        Self {
            items,
            mode: AccordionMode::Single,
            collapsible: true,
            default_expanded: Vec::new(),
            expanded_values: None,
            on_change: None,
            chevron_placement: ChevronPlacement::Trailing,
            chevron_icon: None,
            variant: None,
            size: None,
            focus_handles,
            accessible_label: None,
            transition_duration: Duration::from_millis(160),
            material: MaterialPreference::Follow,
            scopes: Vec::new(),
            theme: None,
            style: StylePatch::default(),
            dynamic_style: None,
        }
    }

    /// Selects single-item or multi-item expansion mode (default: [`AccordionMode::Single`]).
    pub fn mode(mut self, mode: AccordionMode) -> Self {
        self.mode = mode;
        self
    }

    /// Controls whether the last remaining open item may be collapsed (default: `true`).
    pub fn collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    /// Sets the initially expanded item values when uncontrolled.
    pub fn default_expanded(
        mut self,
        values: impl IntoIterator<Item = impl Into<SharedString>>,
    ) -> Self {
        self.default_expanded = values.into_iter().map(Into::into).collect();
        self
    }

    /// Binds a controlled/two-way signal storing currently expanded item values.
    pub fn expanded_values(mut self, expanded: Signal<Vec<SharedString>>) -> Self {
        self.expanded_values = Some(expanded);
        self
    }

    /// Registers a callback invoked with the updated slice of expanded item values.
    pub fn on_change(
        mut self,
        handler: impl Fn(&[SharedString], &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }

    /// Selects chevron placement across section headers (`Trailing` by default on [`Accordion`]).
    pub fn chevron_placement(mut self, placement: ChevronPlacement) -> Self {
        self.chevron_placement = placement;
        self
    }

    /// Overrides the chevron indicator icon for all items.
    pub fn chevron_icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.chevron_icon = Some(icon.into());
        self
    }

    /// Selects a named recipe variant (`"default"`, `"bordered"`, `"card"`, or `"ghost"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Attaches an explicit [`FocusHandle`] to a specific item trigger by index.
    pub fn item_focus_handle(mut self, index: usize, handle: FocusHandle) -> Self {
        if let Some(slot) = self.focus_handles.get_mut(index) {
            *slot = Some(handle);
        }
        self
    }

    /// Sets the accessible label on the [`Role::Group`] accordion container.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Sets the transition and chevron rotation duration (`Duration::ZERO` snaps immediately).
    pub fn transition_duration(mut self, duration: Duration) -> Self {
        self.transition_duration = duration;
        self
    }

    /// Pins this accordion to a fixed [`MaterialMode`].
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds a reactive `Option<MaterialMode>` signal (`None` follows global material).
    pub fn material_mode_signal(mut self, signal: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(signal);
        self
    }

    /// Applies an instance-level theme scope stack entry.
    pub fn scope(mut self, scope: ThemeScope) -> Self {
        self.scopes.push(scope);
        self
    }

    /// Binds an explicit [`ThemeRuntime`] instead of looking up the context runtime.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Binds a reactive instance-level [`StylePatch`] signal.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }
}

impl WidgetStyled for Accordion {
    type Part = AccordionPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Accordion {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let icons = resolve_icons(cx, &WidgetIcons::default());
        let cfg = Rc::new(ComponentStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(accordion_size_patch),
            instance_patch: self.style,
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        });

        let root_visual = cx
            .derived({
                let cfg = Rc::clone(&cfg);
                move |r| compute_accordion_root_visual(r, &cfg)
            })
            .expect("accordion root visual signal");

        let item_count = self.items.len();
        let initial_disabled: Vec<bool> = self
            .items
            .iter()
            .map(|item| item.disabled.read_in(cx).unwrap_or(false))
            .collect();
        let initial_expanded = normalize_uncontrolled_expanded(
            self.default_expanded,
            &self.items,
            &initial_disabled,
            self.mode,
            self.collapsible,
        );
        let expanded_sig = self
            .expanded_values
            .unwrap_or_else(|| cx.signal(initial_expanded));

        let initial_focused = {
            let expanded_snapshot = cx.read(expanded_sig).cloned().unwrap_or_default();
            self.items
                .iter()
                .enumerate()
                .find(|(idx, item)| {
                    !initial_disabled.get(*idx).copied().unwrap_or(false)
                        && expanded_snapshot.iter().any(|v| v == &item.value)
                })
                .or_else(|| {
                    self.items
                        .iter()
                        .enumerate()
                        .find(|(idx, _)| !initial_disabled.get(*idx).copied().unwrap_or(false))
                })
                .map(|(idx, _)| idx)
                .unwrap_or(0)
        };
        let focused_index = cx.signal(initial_focused);

        let disabled_props: Rc<[Property<bool>]> = self
            .items
            .iter()
            .map(|item| item.disabled.clone())
            .collect();
        let effective_active = cx
            .derived({
                let disabled_props = Rc::clone(&disabled_props);
                move |r| {
                    let fb = *r.read(focused_index)?;
                    if let Some(prop) = disabled_props.get(fb)
                        && !r.read_prop(prop)?
                    {
                        return Ok(fb);
                    }
                    for (idx, prop) in disabled_props.iter().enumerate() {
                        if !r.read_prop(prop)? {
                            return Ok(idx);
                        }
                    }
                    Ok(0)
                }
            })
            .expect("accordion effective active focus index");

        let roving = RovingFocus::new(effective_active, move |target_index, cx| {
            cx.set(focused_index, target_index)
        })
        .orientation(RovingOrientation::Vertical)
        .loop_navigation(true)
        .home_end(true);

        let transition_duration = self.transition_duration;
        let timing = timing_for_runtime(runtime, transition_duration, cx);
        let mode = self.mode;
        let collapsible = self.collapsible;
        let on_change = self.on_change;
        let has_outer_border = cfg.variant.as_deref() == Some("bordered");

        let mut container = div()
            .w_full()
            .flex()
            .flex_col()
            .items_stretch()
            .gap(Property::from_signal(root_visual, |v| v.gap))
            .rounded(Property::from_signal(root_visual, |v| v.radius))
            .bg(Property::from_signal(root_visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(root_visual, |v| v.border_width))
            .border_style(Property::from_signal(root_visual, |v| v.border_style))
            .border_color(Property::from_signal(root_visual, |v| v.border_color))
            .role(Role::Group);

        if let Some(label) = self.accessible_label {
            container = container.label(label);
        }

        for (index, item) in self.items.into_iter().enumerate() {
            let value = item.value;
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);
            let disabled_prop = item.disabled;
            let disabled_sig = cx
                .derived({
                    let disabled_prop = disabled_prop.clone();
                    move |r| Ok(r.read_prop(&disabled_prop)?)
                })
                .expect("accordion item disabled signal");

            let is_open = cx
                .derived({
                    let value = value.clone();
                    move |r| Ok(r.read(expanded_sig)?.iter().any(|v| v == &value))
                })
                .expect("accordion item open signal");

            let visual = cx
                .derived({
                    let cfg = Rc::clone(&cfg);
                    move |r| {
                        compute_accordion_item_visual(
                            r,
                            &cfg,
                            (is_open, hovered, pressed, focus_visible),
                            disabled_sig,
                            transition_duration,
                        )
                    }
                })
                .expect("accordion item visual signal");

            let initial_touch = cx
                .read(visual)
                .map(|v| v.touch_min_target)
                .unwrap_or_else(|_| px(44.0));
            let animations_enabled = cx
                .derived(move |r| Ok(r.read(visual)?.animations_enabled))
                .expect("accordion item animations_enabled");
            let chevron_visual = cx
                .derived(move |r| {
                    let v = r.read(visual)?;
                    Ok(ChevronVisual {
                        size: v.chevron_size,
                        fg: v.chevron_fg,
                    })
                })
                .expect("accordion item chevron visual");

            let toggle_item: OpenChangeCallback = {
                let value = value.clone();
                let on_change = on_change.clone();
                Rc::new(move |desired_open: bool, cx: &mut Context<'_>| {
                    if *cx.read(disabled_sig)? {
                        return Ok(());
                    }
                    let current = cx.read(expanded_sig)?.clone();
                    if let Some(next) = apply_accordion_toggle(
                        &current,
                        &value,
                        Some(desired_open),
                        mode,
                        collapsible,
                    ) {
                        cx.set(expanded_sig, next.clone())?;
                        if let Some(cb) = &on_change {
                            cb(&next, cx)?;
                        }
                    }
                    Ok(())
                })
            };

            let trigger_sem = SemanticHandle::new();
            let content_sem = SemanticHandle::new();

            let press_behavior = Pressable::new({
                let toggle_item = Rc::clone(&toggle_item);
                move |cx| {
                    if *cx.read(disabled_sig)? {
                        return Ok(());
                    }
                    cx.set(focused_index, index)?;
                    let next_open = !*cx.read(is_open)?;
                    toggle_item(next_open, cx)
                }
            })
            .pressed_signal(pressed);

            let mut roving_item = RovingItem::new(index).disabled(disabled_prop);
            if let Some(Some(handle)) = self.focus_handles.get(index) {
                roving_item = roving_item.handle(*handle);
            }

            let chevron_node =
                default_chevron_spec(self.chevron_placement, self.chevron_icon.as_ref(), &icons)
                    .map(|(chevron_icon, max_deg)| {
                        render_chevron_badge(
                            chevron_icon,
                            max_deg,
                            chevron_visual,
                            is_open,
                            animations_enabled,
                            transition_duration,
                            cx,
                        )
                    });

            let mut trigger = div()
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .min_h(Property::from_signal(visual, |v| v.trigger_height))
                .pl(Property::from_signal(visual, |v| v.trigger_padding_x))
                .pr(Property::from_signal(visual, |v| v.trigger_padding_x))
                .gap(Property::from_signal(visual, |v| v.trigger_gap))
                .rounded(Property::from_signal(visual, |v| v.trigger_radius))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.trigger_bg.clone())
                }))
                .opacity(Property::from_signal(visual, |v| v.trigger_opacity))
                .cursor(Property::from_signal(visual, |v| v.trigger_cursor))
                .outline_style(Property::from_signal(visual, |v| v.outline_style))
                .outline_width(Property::from_signal(visual, |v| v.outline_width))
                .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
                .outline_color(Property::from_signal(visual, |v| v.outline_color))
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::Opacity,
                    ],
                    timing,
                )
                .touch_min_size(Size {
                    width: initial_touch,
                    height: initial_touch,
                })
                .label(item.title.clone())
                .pressable(press_behavior)
                .roving_item(&roving, roving_item)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .on_blur(move |cx| cx.set(focus_visible, false));

            trigger = attach_expand_collapse_semantics(
                trigger,
                is_open,
                disabled_sig,
                trigger_sem,
                content_sem,
                move |next, cx| toggle_item(next, cx),
            );

            let mut leading_chevron = None;
            let mut trailing_chevron = None;
            match self.chevron_placement {
                ChevronPlacement::Leading => leading_chevron = chevron_node,
                ChevronPlacement::Trailing => trailing_chevron = chevron_node,
                ChevronPlacement::None => {}
            }

            if let Some(chev) = leading_chevron {
                trigger = trigger.child(chev);
            }

            if let Some(icon) = item.icon {
                let icon_fg = cx
                    .derived(move |r| Ok(r.read(visual)?.icon_fg))
                    .expect("accordion icon_fg");
                let icon_cx = IconContext {
                    size: Property::from_signal(visual, |v| v.icon_size),
                    color: icon_fg,
                };
                trigger = trigger.child(icon.render(&icon_cx, cx));
            }

            let mut text_col = div()
                .flex()
                .flex_1()
                .min_w(px(0.0))
                .flex_col()
                .gap(px(2.0))
                .child(
                    text(item.title)
                        .text_color(Property::from_signal(visual, |v| v.title_fg))
                        .text_size(Property::from_signal(visual, |v| v.title_font_size))
                        .font_weight(Property::from_signal(visual, |v| v.title_font_weight)),
                );

            if let Some(subtitle) = item.subtitle {
                text_col = text_col.child(
                    text(subtitle)
                        .text_color(Property::from_signal(visual, |v| v.content_fg))
                        .text_size(Property::from_signal(visual, |v| v.content_font_size)),
                );
            }

            trigger = trigger.child(text_col);

            if let Some(extra) = item.extra {
                trigger = trigger.child(extra);
            }
            if let Some(chev) = trailing_chevron {
                trigger = trigger.child(chev);
            }

            let region = div()
                .w_full()
                .flex_col()
                .items_stretch()
                .display(Property::from_signal(is_open, |&open| {
                    if open { Display::Flex } else { Display::None }
                }))
                .pl(Property::from_signal(visual, |v| v.content_padding_x))
                .pr(Property::from_signal(visual, |v| v.content_padding_x))
                .pt(Property::from_signal(visual, |v| v.content_padding_y))
                .pb(Property::from_signal(visual, |v| v.content_padding_y))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.content_bg.clone())
                }))
                .text_color(Property::from_signal(visual, |v| v.content_fg))
                .text_size(Property::from_signal(visual, |v| v.content_font_size))
                .role(Role::Region)
                .track_semantics(content_sem)
                .labelled_by(trigger_sem)
                .child(item.content);

            let is_last = index + 1 == item_count;
            let show_bottom_divider = !has_outer_border || !is_last;

            let mut item_box = div()
                .w_full()
                .flex()
                .flex_col()
                .items_stretch()
                .rounded(Property::from_signal(visual, |v| v.item_radius))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.item_bg.clone())
                }))
                .border(Property::from_signal(visual, |v| v.item_border_width))
                .border_style(Property::from_signal(visual, |v| v.item_border_style))
                .border_color(Property::from_signal(visual, |v| v.item_border_color))
                .shadow(Property::from_signal(visual, |v| v.item_shadows.clone()))
                .child(trigger)
                .child(region);

            if show_bottom_divider {
                item_box = item_box
                    .border_b(Property::from_signal(visual, |v| v.item_divider_width))
                    .border_bottom_style(BorderStyle::Solid)
                    .border_bottom_color(Property::from_signal(visual, |v| v.item_border_color));
            }

            container = container.child(item_box);
        }

        container
    }
}
