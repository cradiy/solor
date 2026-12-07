//! Inline status and feedback [`Alert`] banner with semantic kinds, optional description,
//! action controls, and dismissible close button.
use std::{rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Pixels, Pressable, ReadContext,
    Render, Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, div, px, rgb,
    semantics::{LiveRegion, Role},
    style::{Background, BorderStyle, Cursor, Display, Property},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
    read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_background,
    resolved_border_fill, resolved_color, resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type VoidCallback = Rc<dyn Fn(&mut Context<'_>) -> Result<()>>;

const ALERT_PARTS: &[&str] = &["icon", "title", "description", "actions", "close_button"];

/// Sub-part selectors exposed by [`Alert`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AlertPart {
    /// Leading semantic status icon.
    Icon,
    /// Primary alert heading line.
    Title,
    /// Optional supporting explanation text.
    Description,
    /// Optional trailing or stacked action row.
    Actions,
    /// Dismiss button rendered when [`Alert::closable`] or [`Alert::on_close`] is set.
    CloseButton,
}

impl Part for AlertPart {
    fn name(&self) -> &str {
        match self {
            Self::Icon => "icon",
            Self::Title => "title",
            Self::Description => "description",
            Self::Actions => "actions",
            Self::CloseButton => "close_button",
        }
    }
}

/// Semantic tone of an [`Alert`] banner, controlling default icon, variant, and live region.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlertKind {
    /// Neutral informational note (`Role::Status`, `LiveRegion::Polite`).
    Neutral,
    /// General informational banner (`Role::Status`, `LiveRegion::Polite`).
    #[default]
    Info,
    /// Positive completion confirmation (`Role::Status`, `LiveRegion::Polite`).
    Success,
    /// Cautionary warning notice (`Role::Alert`, `LiveRegion::Assertive`).
    Warning,
    /// Error or failure notice (`Role::Alert`, `LiveRegion::Assertive`).
    Error,
}

impl AlertKind {
    fn variant_name(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Info => "info",
            Self::Success => "success",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }

    fn default_icon(self) -> BuiltinIcon {
        match self {
            Self::Neutral | Self::Info => BuiltinIcon::Info,
            Self::Success => BuiltinIcon::CircleCheck,
            Self::Warning => BuiltinIcon::CircleAlert,
            Self::Error => BuiltinIcon::CircleX,
        }
    }

    fn semantics(self) -> (Role, LiveRegion) {
        match self {
            Self::Warning | Self::Error => (Role::Alert, LiveRegion::Assertive),
            Self::Neutral | Self::Info | Self::Success => (Role::Status, LiveRegion::Polite),
        }
    }
}

fn alert_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .px(px(12.0))
                .py(px(9.0))
                .gap(px(10.0))
                .part(PartName("icon".into()), |s| s.w(px(16.0)).h(px(16.0)))
                .part(PartName("title".into()), |s| s.text_size(px(13.0)))
                .part(PartName("description".into()), |s| s.text_size(px(12.0)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(20.0)).h(px(20.0))
                }),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .px(px(18.0))
                .py(px(15.0))
                .gap(px(14.0))
                .part(PartName("icon".into()), |s| s.w(px(20.0)).h(px(20.0)))
                .part(PartName("title".into()), |s| s.text_size(px(14.5)))
                .part(PartName("description".into()), |s| s.text_size(px(13.5)))
                .part(PartName("close_button".into()), |s| {
                    s.w(px(28.0)).h(px(28.0))
                }),
        ),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct AlertVisual {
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
    icon_size: Pixels,
    icon_fg: Rgba,
    title_fg: Rgba,
    title_size: Pixels,
    title_weight: u16,
    desc_fg: Rgba,
    desc_size: Pixels,
    desc_weight: u16,
    actions_gap: Pixels,
    animations_enabled: bool,
}

impl AlertVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            width: Length::Auto,
            padding_top: px(12.0),
            padding_right: px(14.0),
            padding_bottom: px(12.0),
            padding_left: px(14.0),
            gap: px(12.0),
            radius: px(10.0).into(),
            bg: Fill::Solid(rgb(0xffeeee)),
            border_width: px(1.0),
            border_style: BorderStyle::Solid,
            border_fill: Fill::Solid(err),
            opacity: 1.0,
            icon_size: px(18.0),
            icon_fg: err,
            title_fg: err,
            title_size: px(13.5),
            title_weight: 600,
            desc_fg: err,
            desc_size: px(13.0),
            desc_weight: 400,
            actions_gap: px(8.0),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct CloseButtonVisual {
    width: Pixels,
    height: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
}

#[derive(Clone)]
struct AlertConfig {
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

impl AlertConfig {
    fn compute_visual(&self, r: &ReadContext<'_>) -> Result<AlertVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<AlertVisual, StyleError> {
            let recipe = state.styles.recipe("alert")?;
            if recipe
                .parts
                .iter()
                .any(|part| !ALERT_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new("alert.parts", "unsupported alert part"));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                ALERT_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, ALERT_PARTS)?;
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

            let fg = resolved_color(&root.foreground, rgb(0x1f2329));
            let width = match root.width {
                Resolved::Value(w) => Length::from(w),
                _ => Length::Auto,
            };

            Ok(AlertVisual {
                width,
                padding_top: resolved_px(&root.padding_top, 12.0),
                padding_right: resolved_px(&root.padding_right, 14.0),
                padding_bottom: resolved_px(&root.padding_bottom, 12.0),
                padding_left: resolved_px(&root.padding_left, 14.0),
                gap: resolved_px(&root.gap, 12.0),
                radius: resolved_px(&root.radius, 10.0).into(),
                bg: resolved_background(&root, rgb(0xf6f7f9)),
                border_width: resolved_px(&root.border_width, 1.0),
                border_style: root.border_style.unwrap_or(BorderStyle::Solid),
                border_fill: resolved_border_fill(&root, rgb(0xd9d9d9)),
                opacity: resolved_opacity(&root.opacity, 1.0),
                icon_size: resolved_px(&icon.width, 18.0),
                icon_fg: resolved_color(&icon.foreground, fg),
                title_fg: resolved_color(&title.foreground, fg),
                title_size: resolved_px(&title.font_size, 13.5),
                title_weight: title.font_weight.unwrap_or(600),
                desc_fg: resolved_color(&desc.foreground, fg),
                desc_size: resolved_px(&desc.font_size, 13.0),
                desc_weight: desc.font_weight.unwrap_or(400),
                actions_gap: resolved_px(&actions.gap, 8.0),
                animations_enabled: !state.reduced_motion,
            })
        };

        Ok(build().unwrap_or_else(|_| AlertVisual::error_fallback()))
    }

    fn compute_close_button(
        &self,
        r: &ReadContext<'_>,
        hovered: bool,
        pressed: bool,
        focus_visible: bool,
    ) -> Result<CloseButtonVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<CloseButtonVisual, StyleError> {
            let recipe = state.styles.recipe("alert")?;
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let states = build_state_selector(false, hovered, pressed, focus_visible, false, false);
            let close = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("close_button"),
            )?;

            let transparent = Rgba::new(0, 0, 0, 0);
            let (outline_style, outline_width, outline_offset, outline_color) =
                focus_ring(focus_visible, false, &close.focus_ring_color);

            Ok(CloseButtonVisual {
                width: resolved_px(&close.width, 24.0),
                height: resolved_px(&close.height, 24.0),
                radius: resolved_px(&close.radius, 6.0).into(),
                bg: resolved_background(&close, transparent),
                fg: resolved_color(&close.foreground, rgb(0x667085)),
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
            })
        };

        Ok(build().unwrap_or_else(|_| {
            let transparent = Rgba::new(0, 0, 0, 0);
            CloseButtonVisual {
                width: px(24.0),
                height: px(24.0),
                radius: px(6.0).into(),
                bg: Fill::Solid(transparent),
                fg: rgb(0xb91c1c),
                outline_style: BorderStyle::None,
                outline_width: px(0.0).into(),
                outline_offset: px(0.0).into(),
                outline_color: transparent,
            }
        }))
    }
}

/// Inline status banner displaying a semantic icon, title, optional description,
/// action elements, and an optional dismiss button.
pub struct Alert {
    kind: AlertKind,
    title: Property<SharedString>,
    description: Option<Property<SharedString>>,
    icon: Option<IconSource>,
    show_icon: bool,
    actions: Vec<AnyElement>,
    closable: bool,
    on_close: Option<VoidCallback>,
    open: Option<Property<bool>>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl Alert {
    /// Creates an informational [`Alert`] with the given `title`.
    pub fn new(title: impl Into<Property<SharedString>>) -> Self {
        Self {
            kind: AlertKind::Info,
            title: title.into(),
            description: None,
            icon: None,
            show_icon: true,
            actions: Vec::new(),
            closable: false,
            on_close: None,
            open: None,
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

    /// Creates an informational [`AlertKind::Info`] banner.
    pub fn info(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Info)
    }

    /// Creates a positive [`AlertKind::Success`] banner.
    pub fn success(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Success)
    }

    /// Creates a cautionary [`AlertKind::Warning`] banner.
    pub fn warning(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Warning)
    }

    /// Creates an error [`AlertKind::Error`] banner.
    pub fn error(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Error)
    }

    /// Creates a neutral [`AlertKind::Neutral`] banner.
    pub fn neutral(title: impl Into<Property<SharedString>>) -> Self {
        Self::new(title).kind(AlertKind::Neutral)
    }

    /// Sets supporting description copy displayed beneath the alert title.
    pub fn description(mut self, description: impl Into<Property<SharedString>>) -> Self {
        self.description = Some(description.into());
        self
    }

    /// Changes the semantic [`AlertKind`], updating the default icon, variant, and live role.
    pub fn kind(mut self, kind: AlertKind) -> Self {
        self.kind = kind;
        self
    }

    /// Overrides the leading semantic status icon.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self.show_icon = true;
        self
    }

    /// Hides the leading icon.
    pub fn hide_icon(mut self) -> Self {
        self.show_icon = false;
        self
    }

    /// Appends an action element (such as a [`super::Button`]) inside the alert actions row.
    pub fn action(mut self, action: impl IntoElement + 'static) -> Self {
        self.actions.push(action.into_element());
        self
    }

    /// Shows or hides the trailing dismiss button.
    pub fn closable(mut self, closable: bool) -> Self {
        self.closable = closable;
        self
    }

    /// Registers a dismiss callback and implicitly enables [`Alert::closable`].
    pub fn on_close(mut self, handler: impl Fn(&mut Context<'_>) -> Result<()> + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self.closable = true;
        self
    }

    /// Controls visibility externally; when omitted, clicking dismiss hides the banner locally.
    pub fn open(mut self, open: impl Into<Property<bool>>) -> Self {
        self.open = Some(open.into());
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named `"alert"` recipe variant (`"neutral"`, `"info"`, `"success"`, `"warning"`,
    /// `"error"`, or `"solid"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides icon slots resolved for the status or dismiss icon.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets how this alert resolves theme surfaces and materials.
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
        let effective_variant = self
            .variant
            .as_deref()
            .unwrap_or_else(|| self.kind.variant_name());
        validate_component_style(
            context,
            styles,
            "alert",
            ALERT_PARTS,
            &self.scopes,
            &self.style,
            Some(effective_variant),
        )
    }
}

impl WidgetStyled for Alert {
    type Part = AlertPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Alert {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = resolve_icons(cx, &self.icons);
        let effective_variant = self
            .variant
            .unwrap_or_else(|| self.kind.variant_name().to_string());

        let cfg = AlertConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: Some(effective_variant),
            size_layer: self.size.and_then(alert_size_patch),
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
            .expect("alert visual");

        let dismissed = cx.signal(false);
        let open_prop = self.open;
        let has_controlled_open = open_prop.is_some();
        let is_open = cx
            .derived(move |r| match &open_prop {
                Some(prop) => Ok(r.read_prop(prop)?),
                None => Ok(!*r.read(dismissed)?),
            })
            .expect("alert open state");

        let icon_fg = cx
            .derived(move |r| Ok(r.read(visual)?.icon_fg))
            .expect("alert icon fg");

        let leading_icon = self.show_icon.then(|| {
            let source = self
                .icon
                .unwrap_or_else(|| resolved_icons.resolve(self.kind.default_icon()));
            let el = source.render(
                &IconContext {
                    size: Property::from_signal(visual, |v| Length::from(v.icon_size)),
                    color: icon_fg,
                },
                cx,
            );
            div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .pt(px(1.0))
                .child(el)
        });

        let mut text_col = div()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                text(self.title.clone())
                    .text_color(Property::from_signal(visual, |v| v.title_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.title_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.title_weight)),
            );

        if let Some(desc_prop) = self.description {
            text_col = text_col.child(
                text(desc_prop)
                    .text_color(Property::from_signal(visual, |v| v.desc_fg))
                    .text_size(Property::from_signal(visual, |v| {
                        AbsoluteLength::from(v.desc_size)
                    }))
                    .font_weight(Property::from_signal(visual, |v| v.desc_weight)),
            );
        }

        if !self.actions.is_empty() {
            let mut actions_row = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .pt(px(4.0))
                .gap(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.actions_gap)
                }));
            for action in self.actions {
                actions_row = actions_row.child(action);
            }
            text_col = text_col.child(actions_row);
        }

        let close_btn = self.closable.then(|| {
            let hovered = cx.signal(false);
            let pressed = cx.signal(false);
            let focus_visible = cx.signal(false);

            let btn_vis = cx
                .derived({
                    let cfg = cfg.clone();
                    move |r| {
                        cfg.compute_close_button(
                            r,
                            *r.read(hovered)?,
                            *r.read(pressed)?,
                            *r.read(focus_visible)?,
                        )
                    }
                })
                .expect("alert close button visual");

            let anim_duration = cx
                .read(visual)
                .map(|v| {
                    if v.animations_enabled {
                        Duration::from_millis(120)
                    } else {
                        Duration::ZERO
                    }
                })
                .unwrap_or(Duration::ZERO);
            let timing = Transition::new(anim_duration).ease_out();

            let fg_sig = cx
                .derived(move |r| Ok(r.read(btn_vis)?.fg))
                .expect("alert close fg");
            let glyph = resolved_icons.resolve(BuiltinIcon::Clear).render(
                &IconContext {
                    size: Property::from(Length::from(px(12.0))),
                    color: fg_sig,
                },
                cx,
            );

            let on_close = self.on_close;
            let press = Pressable::new(move |cx| {
                if !has_controlled_open {
                    cx.set(dismissed, true)?;
                }
                if let Some(cb) = &on_close {
                    cb(cx)?;
                }
                Ok(())
            })
            .pressed_signal(pressed);

            div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .w(Property::from_signal(btn_vis, |v| Length::from(v.width)))
                .h(Property::from_signal(btn_vis, |v| Length::from(v.height)))
                .rounded(Property::from_signal(btn_vis, |v| v.radius))
                .bg(Property::from_signal(btn_vis, |v| {
                    Background::Fixed(v.bg.clone())
                }))
                .outline_style(Property::from_signal(btn_vis, |v| v.outline_style))
                .outline_width(Property::from_signal(btn_vis, |v| v.outline_width))
                .outline_offset(Property::from_signal(btn_vis, |v| v.outline_offset))
                .outline_color(Property::from_signal(btn_vis, |v| v.outline_color))
                .transition(
                    [
                        TransitionProperty::BackgroundColor,
                        TransitionProperty::OutlineColor,
                    ],
                    timing,
                )
                .cursor(Cursor::Pointer)
                .role(Role::Button)
                .label("Dismiss alert")
                .tab_stop(true)
                .on_hover(move |entered, cx| cx.set(hovered, entered))
                .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
                .pressable(press)
                .child(glyph)
        });

        let (role, live_region) = self.kind.semantics();

        div()
            .display(Property::from_signal(is_open, |&open| {
                if open { Display::Flex } else { Display::None }
            }))
            .flex_row()
            .items_start()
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
            .role(role)
            .live(live_region)
            .label(self.title)
            .when_some(leading_icon, |d, icon| d.child(icon))
            .child(text_col)
            .when_some(close_btn, |d, btn| d.child(btn))
    }
}
