//! User and team [`Avatar`] badges with image rendering, Unicode initials fallback,
//! presence status dot, and overlapping [`AvatarGroup`] overflow stacks.
use std::rc::Rc;

use anyhow::Result;
use solor::{
    AbsoluteLength, Context, Fill, ImageSource, IntoElement, Pixels, ReadContext, Render, Rgba,
    SharedString, Signal, Styled, div, image, px, rgb,
    semantics::Role,
    style::{Background, BorderStyle, ObjectFit, Property},
    text,
};

use super::shared::{
    PatchValidationCache, build_resolve_context, build_state_selector, read_dynamic_style,
    resolve_material_mode, resolve_with_layers, resolved_background, resolved_border_fill,
    resolved_color, resolved_opacity, resolved_px, validate_component_style,
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, PartName, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

const AVATAR_PARTS: &[&str] = &["fallback", "image", "status", "overflow"];

/// Sub-part selectors exposed by [`Avatar`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AvatarPart {
    /// Initials or fallback icon surface behind any loaded image.
    Fallback,
    /// Loaded image overlay.
    Image,
    /// Presence indicator badge anchored to the bottom-right corner.
    Status,
    /// Trailing `+{n}` summary badge rendered by [`AvatarGroup`].
    Overflow,
}

impl Part for AvatarPart {
    fn name(&self) -> &str {
        match self {
            Self::Fallback => "fallback",
            Self::Image => "image",
            Self::Status => "status",
            Self::Overflow => "overflow",
        }
    }
}

/// Outer corner geometry of an [`Avatar`] or [`AvatarGroup`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AvatarShape {
    /// Circular badge (`radius = 999px`).
    #[default]
    Circle,
    /// Softly rounded square badge.
    Rounded,
}

/// Optional presence indicator dot displayed on the corner of an [`Avatar`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AvatarStatus {
    /// Active / available presence (`success` token).
    Online,
    /// Do not disturb / busy presence (`error` token).
    Busy,
    /// Idle / away presence (`warning` token).
    Away,
    /// Disconnected / offline presence (`foreground_muted` token).
    Offline,
}

impl AvatarStatus {
    fn token_name(self) -> &'static str {
        match self {
            Self::Online => "success",
            Self::Busy => "error",
            Self::Away => "warning",
            Self::Offline => "foreground_muted",
        }
    }

    fn fallback_color(self) -> Rgba {
        match self {
            Self::Online => rgb(0x237a40),
            Self::Busy => rgb(0xb91c1c),
            Self::Away => rgb(0xfbbf24),
            Self::Offline => rgb(0x7c8594),
        }
    }
}

/// Extracts up to two uppercase Unicode initials from a display `name`.
pub(crate) fn extract_initials(name: &str) -> SharedString {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c == '-' || c == '_')
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() {
        return SharedString::from("");
    }
    let mut out = String::new();
    if let Some(first) = words[0].chars().next() {
        for up in first.to_uppercase() {
            out.push(up);
        }
    }
    if words.len() > 1
        && let Some(last) = words[words.len() - 1].chars().next()
    {
        for up in last.to_uppercase() {
            out.push(up);
        }
    }
    SharedString::from(out)
}

pub(crate) fn compute_group_counts(total: usize, max_visible: usize) -> (usize, usize) {
    if max_visible == 0 {
        return (0, total);
    }
    let shown = total.min(max_visible);
    let overflow = total.saturating_sub(shown);
    (shown, overflow)
}

fn avatar_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .w(px(26.0))
                .h(px(26.0))
                .part(PartName("fallback".into()), |s| s.text_size(px(10.5)))
                .part(PartName("status".into()), |s| s.w(px(8.0)).h(px(8.0)))
                .part(PartName("overflow".into()), |s| s.text_size(px(10.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .w(px(44.0))
                .h(px(44.0))
                .part(PartName("fallback".into()), |s| s.text_size(px(16.0)))
                .part(PartName("status".into()), |s| s.w(px(12.0)).h(px(12.0)))
                .part(PartName("overflow".into()), |s| s.text_size(px(13.5))),
        ),
    }
}

#[derive(Clone, Debug, PartialEq)]
struct AvatarVisual {
    size: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    border_width: Pixels,
    border_fill: Fill,
    opacity: f32,
    fallback_fg: Rgba,
    fallback_size: Pixels,
    fallback_weight: u16,
    icon_size: Pixels,
    image_opacity: f32,
    status_size: Pixels,
    status_ring_width: Pixels,
    status_ring_fill: Fill,
    status_color: Rgba,
    overflow_bg: Fill,
    overflow_fg: Rgba,
    overflow_size: Pixels,
    overflow_weight: u16,
    overflow_ring_width: Pixels,
    overflow_ring_fill: Fill,
}

impl AvatarVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            size: px(34.0),
            radius: px(999.0).into(),
            bg: Fill::Solid(rgb(0xf0f1f4)),
            border_width: px(1.0),
            border_fill: Fill::Solid(err),
            opacity: 1.0,
            fallback_fg: err,
            fallback_size: px(13.0),
            fallback_weight: 600,
            icon_size: px(16.0),
            image_opacity: 1.0,
            status_size: px(10.0),
            status_ring_width: px(2.0),
            status_ring_fill: Fill::Solid(rgb(0xffffff)),
            status_color: err,
            overflow_bg: Fill::Solid(rgb(0xf0f1f4)),
            overflow_fg: err,
            overflow_size: px(12.0),
            overflow_weight: 600,
            overflow_ring_width: px(2.0),
            overflow_ring_fill: Fill::Solid(rgb(0xffffff)),
        }
    }
}

#[derive(Clone)]
struct AvatarConfig {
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

impl AvatarConfig {
    fn compute_visual(
        &self,
        r: &ReadContext<'_>,
        shape: AvatarShape,
        status: Option<AvatarStatus>,
    ) -> Result<AvatarVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<AvatarVisual, StyleError> {
            let recipe = state.styles.recipe("avatar")?;
            if recipe
                .parts
                .iter()
                .any(|part| !AVATAR_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new("avatar.parts", "unsupported avatar part"));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                AVATAR_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, AVATAR_PARTS)?;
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
            let fallback = resolve(Some("fallback"))?;
            let image_part = resolve(Some("image"))?;
            let status_part = resolve(Some("status"))?;
            let overflow_part = resolve(Some("overflow"))?;

            let transparent = Rgba::new(0, 0, 0, 0);
            let width = resolved_px(&root.width, 34.0);
            let height = resolved_px(&root.height, width.get());
            let side = width.max(height);
            let radius = match shape {
                AvatarShape::Circle => px(999.0),
                AvatarShape::Rounded => px((side.get() * 0.24).clamp(6.0, 14.0)),
            };

            let status_color = if let Some(kind) = status {
                let status_val = crate::style::Token::<Rgba>::new(kind.token_name()).into();
                context
                    .resolve(&status_val)
                    .unwrap_or_else(|_| kind.fallback_color())
            } else {
                resolved_color(&status_part.background, rgb(0x237a40))
            };

            Ok(AvatarVisual {
                size: side,
                radius: radius.into(),
                bg: resolved_background(&root, rgb(0xe7e9ee)),
                border_width: resolved_px(&root.border_width, 1.0),
                border_fill: resolved_border_fill(&root, transparent),
                opacity: resolved_opacity(&root.opacity, 1.0),
                fallback_fg: resolved_color(
                    &fallback.foreground,
                    resolved_color(&root.foreground, rgb(0x475467)),
                ),
                fallback_size: resolved_px(&fallback.font_size, 13.0),
                fallback_weight: fallback.font_weight.unwrap_or(600),
                icon_size: px((side.get() * 0.48).clamp(12.0, 24.0)),
                image_opacity: resolved_opacity(&image_part.opacity, 1.0),
                status_size: resolved_px(&status_part.width, 10.0),
                status_ring_width: resolved_px(&status_part.border_width, 2.0),
                status_ring_fill: resolved_border_fill(&status_part, rgb(0xffffff)),
                status_color,
                overflow_bg: resolved_background(&overflow_part, rgb(0xf0f1f4)),
                overflow_fg: resolved_color(&overflow_part.foreground, rgb(0x475467)),
                overflow_size: resolved_px(&overflow_part.font_size, 12.0),
                overflow_weight: overflow_part.font_weight.unwrap_or(600),
                overflow_ring_width: resolved_px(&overflow_part.border_width, 2.0),
                overflow_ring_fill: resolved_border_fill(&overflow_part, rgb(0xffffff)),
            })
        };

        Ok(build().unwrap_or_else(|_| AvatarVisual::error_fallback()))
    }
}

/// Circular or rounded-square user/entity badge supporting bitmap images, Unicode initials,
/// fallback icons, and presence status indicators.
pub struct Avatar {
    name: Option<Property<SharedString>>,
    initials: Option<Property<SharedString>>,
    image: Option<ImageSource>,
    icon: Option<IconSource>,
    shape: AvatarShape,
    status: Option<AvatarStatus>,
    accessible_label: Option<Property<SharedString>>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl Avatar {
    /// Creates an empty [`Avatar`] rendering a neutral icon fallback unless configured.
    pub fn new() -> Self {
        Self {
            name: None,
            initials: None,
            image: None,
            icon: None,
            shape: AvatarShape::Circle,
            status: None,
            accessible_label: None,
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

    /// Creates an [`Avatar`] deriving fallback initials and default accessible label from `name`.
    pub fn from_name(name: impl Into<Property<SharedString>>) -> Self {
        Self::new().name(name)
    }

    /// Sets the display name used to extract fallback initials and default accessible label.
    pub fn name(mut self, name: impl Into<Property<SharedString>>) -> Self {
        self.name = Some(name.into());
        self
    }

    /// Overrides derived initials with explicit fallback text.
    pub fn initials(mut self, initials: impl Into<Property<SharedString>>) -> Self {
        self.initials = Some(initials.into());
        self
    }

    /// Sets an image source layered above the initials/icon fallback.
    pub fn image(mut self, source: impl Into<ImageSource>) -> Self {
        self.image = Some(source.into());
        self
    }

    /// Sets a custom fallback icon used when neither image nor initials are displayed.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Sets [`AvatarShape::Circle`] (default) or [`AvatarShape::Rounded`].
    pub fn shape(mut self, shape: AvatarShape) -> Self {
        self.shape = shape;
        self
    }

    /// Displays an optional [`AvatarStatus`] presence dot on the bottom-right corner.
    pub fn status(mut self, status: AvatarStatus) -> Self {
        self.status = Some(status);
        self
    }

    /// Overrides the semantic label exposed under `Role::Image`.
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Applies a [`ControlSize`] preset (`Sm` `26px`, `Md` `34px`, or `Lg` `44px`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named `"avatar"` recipe variant (`"default"`, `"subtle"`, `"primary"`,
    /// `"accent"`, or `"bordered"`).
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
            "avatar",
            AVATAR_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl Default for Avatar {
    fn default() -> Self {
        Self::new()
    }
}

impl WidgetStyled for Avatar {
    type Part = AvatarPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Avatar {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = resolve_icons(cx, &self.icons);

        let cfg = AvatarConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(avatar_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };

        let shape = self.shape;
        let status = self.status;
        let visual = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute_visual(r, shape, status)
            })
            .expect("avatar visual");

        let has_initials_or_name = self.initials.is_some() || self.name.is_some();
        let initials_prop = self.initials;
        let name_prop = self.name;
        let fallback_text = cx
            .derived({
                let initials_prop = initials_prop.clone();
                let name_prop = name_prop.clone();
                move |r| {
                    if let Some(prop) = &initials_prop {
                        return Ok(r.read_prop(prop)?);
                    }
                    if let Some(prop) = &name_prop {
                        let name = r.read_prop(prop)?;
                        return Ok(extract_initials(name.as_str()));
                    }
                    Ok(SharedString::from(""))
                }
            })
            .expect("avatar fallback text");

        let a11y_label_prop = self.accessible_label;
        let a11y_label = cx
            .derived(move |r| {
                if let Some(prop) = &a11y_label_prop {
                    return Ok(r.read_prop(prop)?);
                }
                if let Some(prop) = &name_prop {
                    return Ok(r.read_prop(prop)?);
                }
                if let Some(prop) = &initials_prop {
                    return Ok(r.read_prop(prop)?);
                }
                Ok(SharedString::from("Avatar"))
            })
            .expect("avatar label");

        let has_text = cx
            .read(fallback_text)
            .map(|s| !s.is_empty())
            .unwrap_or(false);

        let fallback_child = if has_text || has_initials_or_name {
            text(Property::from_signal(fallback_text, Clone::clone))
                .whitespace_nowrap()
                .text_color(Property::from_signal(visual, |v| v.fallback_fg))
                .text_size(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.fallback_size)
                }))
                .font_weight(Property::from_signal(visual, |v| v.fallback_weight))
                .into_element()
        } else {
            let fg_sig = cx
                .derived(move |r| Ok(r.read(visual)?.fallback_fg))
                .expect("avatar icon fg");
            let source = self
                .icon
                .unwrap_or_else(|| resolved_icons.resolve(BuiltinIcon::Info));
            source.render(
                &IconContext {
                    size: Property::from_signal(visual, |v| solor::Length::from(v.icon_size)),
                    color: fg_sig,
                },
                cx,
            )
        };

        let mut frame = div()
            .w_full()
            .h_full()
            .relative()
            .overflow_hidden()
            .flex()
            .items_center()
            .justify_center()
            .rounded(Property::from_signal(visual, |v| v.radius))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .border(Property::from_signal(visual, |v| {
                AbsoluteLength::from(v.border_width)
            }))
            .border_style(BorderStyle::Solid)
            .border_fill(Property::from_signal(visual, |v| v.border_fill.clone()))
            .child(fallback_child);

        if let Some(src) = self.image {
            frame = frame.child(
                image(src)
                    .absolute()
                    .inset(px(0.0))
                    .w_full()
                    .h_full()
                    .object_fit(ObjectFit::Cover)
                    .opacity(Property::from_signal(visual, |v| v.image_opacity)),
            );
        }

        let status_dot = status.map(|_| {
            div()
                .absolute()
                .bottom(px(-1.0))
                .right(px(-1.0))
                .w(Property::from_signal(visual, |v| {
                    solor::Length::from(v.status_size)
                }))
                .h(Property::from_signal(visual, |v| {
                    solor::Length::from(v.status_size)
                }))
                .rounded(px(999.0))
                .bg(Property::from_signal(visual, |v| {
                    Background::from(v.status_color)
                }))
                .border(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.status_ring_width)
                }))
                .border_style(BorderStyle::Solid)
                .border_fill(Property::from_signal(visual, |v| {
                    v.status_ring_fill.clone()
                }))
        });

        div()
            .relative()
            .flex()
            .flex_shrink(0.0)
            .w(Property::from_signal(visual, |v| {
                solor::Length::from(v.size)
            }))
            .h(Property::from_signal(visual, |v| {
                solor::Length::from(v.size)
            }))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .role(Role::Image)
            .label(Property::from_signal(a11y_label, Clone::clone))
            .child(frame)
            .when_some(status_dot, |d, dot| d.child(dot))
    }
}

/// Horizontal overlapping stack of [`Avatar`] items with an automatic `+{n}` overflow badge.
pub struct AvatarGroup {
    avatars: Vec<Avatar>,
    max_visible: usize,
    overlap: Pixels,
    size: ControlSize,
    shape: AvatarShape,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl AvatarGroup {
    /// Creates an [`AvatarGroup`] displaying up to 4 avatars before showing an overflow count.
    pub fn new(avatars: impl IntoIterator<Item = Avatar>) -> Self {
        Self {
            avatars: avatars.into_iter().collect(),
            max_visible: 4,
            overlap: px(8.0),
            size: ControlSize::Md,
            shape: AvatarShape::Circle,
            scopes: Vec::new(),
            theme: None,
            material: MaterialPreference::Follow,
        }
    }

    /// Sets the maximum number of individual avatars shown before collapsing remaining items into `+{n}`.
    pub fn max_visible(mut self, max: usize) -> Self {
        self.max_visible = max;
        self
    }

    /// Sets horizontal overlap between adjacent badges in logical pixels (defaults to `8px`).
    pub fn overlap(mut self, overlap: Pixels) -> Self {
        self.overlap = overlap.max(px(0.0));
        self
    }

    /// Applies a uniform [`ControlSize`] to all child avatars and the overflow badge.
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    /// Applies a uniform [`AvatarShape`] to all child avatars and the overflow badge.
    pub fn shape(mut self, shape: AvatarShape) -> Self {
        self.shape = shape;
        self
    }

    /// Appends a theme scope layer applied to the group's items and overflow badge.
    pub fn scope(mut self, scope: impl Into<ThemeScope>) -> Self {
        self.scopes.push(scope.into());
        self
    }

    /// Overrides the theme runtime used by this group.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Sets how this group resolves theme surfaces and materials.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds material resolution dynamically to a reactive signal.
    pub fn material_mode_signal(mut self, mode: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(mode);
        self
    }
}

impl Render for AvatarGroup {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));

        let cfg = AvatarConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes.clone(),
            variant: None,
            size_layer: avatar_size_patch(self.size),
            instance_patch: StylePatch::default(),
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: None,
            material_pref: self.material,
        };

        let shape = self.shape;
        let visual = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute_visual(r, shape, None)
            })
            .expect("avatar group visual");

        let (shown, overflow) = compute_group_counts(self.avatars.len(), self.max_visible);
        let overlap = self.overlap;
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .role(Role::Group)
            .label(format!("{} members", self.avatars.len()));

        for (idx, mut avatar) in self.avatars.into_iter().take(shown).enumerate() {
            avatar = avatar
                .size(self.size)
                .shape(self.shape)
                .theme(runtime)
                .part(AvatarPart::Fallback, |s| s);
            for scope in &self.scopes {
                avatar = avatar.scope(scope.clone());
            }
            match self.material {
                MaterialPreference::Follow => {}
                MaterialPreference::Fixed(mode) => avatar = avatar.material_mode(mode),
                MaterialPreference::Dynamic(sig) => avatar = avatar.material_mode_signal(sig),
            }

            let wrapped = div()
                .flex()
                .flex_shrink(0.0)
                .rounded(Property::from_signal(visual, |v| v.radius))
                .border(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.overflow_ring_width)
                }))
                .border_style(BorderStyle::Solid)
                .border_fill(Property::from_signal(visual, |v| {
                    v.overflow_ring_fill.clone()
                }))
                .when(idx > 0, |d| d.ml(px(-overlap.get())))
                .child(avatar);
            row = row.child(wrapped);
        }

        if overflow > 0 {
            let overflow_badge = div()
                .flex()
                .flex_shrink(0.0)
                .items_center()
                .justify_center()
                .w(Property::from_signal(visual, |v| {
                    solor::Length::from(v.size)
                }))
                .h(Property::from_signal(visual, |v| {
                    solor::Length::from(v.size)
                }))
                .rounded(Property::from_signal(visual, |v| v.radius))
                .bg(Property::from_signal(visual, |v| {
                    Background::Fixed(v.overflow_bg.clone())
                }))
                .border(Property::from_signal(visual, |v| {
                    AbsoluteLength::from(v.overflow_ring_width)
                }))
                .border_style(BorderStyle::Solid)
                .border_fill(Property::from_signal(visual, |v| {
                    v.overflow_ring_fill.clone()
                }))
                .when(shown > 0, |d| d.ml(px(-overlap.get())))
                .role(Role::Label)
                .label(format!("{overflow} more"))
                .child(
                    text(format!("+{overflow}"))
                        .whitespace_nowrap()
                        .text_color(Property::from_signal(visual, |v| v.overflow_fg))
                        .text_size(Property::from_signal(visual, |v| {
                            AbsoluteLength::from(v.overflow_size)
                        }))
                        .font_weight(Property::from_signal(visual, |v| v.overflow_weight)),
                );
            row = row.child(overflow_badge);
        }

        row
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_group_counts, extract_initials};

    #[test]
    fn extract_initials_handles_ascii_hyphen_unicode_and_whitespace() {
        assert_eq!(extract_initials("Ada Lovelace").as_str(), "AL");
        assert_eq!(extract_initials("grace").as_str(), "G");
        assert_eq!(extract_initials("Jean-Luc Picard").as_str(), "JP");
        assert_eq!(extract_initials("  mary   jane  watson ").as_str(), "MW");
        assert_eq!(extract_initials("张伟").as_str(), "张");
        assert_eq!(extract_initials("   ").as_str(), "");
    }

    #[test]
    fn compute_group_counts_handles_zero_and_overflow() {
        assert_eq!(compute_group_counts(5, 3), (3, 2));
        assert_eq!(compute_group_counts(3, 4), (3, 0));
        assert_eq!(compute_group_counts(4, 0), (0, 4));
    }
}
