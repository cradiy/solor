//! Hierarchical navigation [`Breadcrumb`] trail with custom separators, reactive items,
//! and automatic middle-segment overflow collapsing into a [`DropdownMenu`].
use std::{ops::Range, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Fill, IntoElement, Length, Pixels, Pressable, ReadContext,
    Render, Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, component, div, px,
    rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property},
    text,
};

use super::{
    DropdownMenu, MenuItem,
    shared::{
        PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
        read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_background,
        resolved_color, resolved_opacity, resolved_px, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, PartName, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type NavigateCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;

const BREADCRUMB_PARTS: &[&str] = &["item", "current", "separator", "icon", "ellipsis"];

/// Sub-part selectors exposed by [`Breadcrumb`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BreadcrumbPart {
    /// Interactive ancestor navigation segment.
    Item,
    /// Terminal non-interactive current location segment.
    Current,
    /// Divider glyph or label rendered between adjacent segments.
    Separator,
    /// Optional leading icon inside a breadcrumb item.
    Icon,
    /// Overflow trigger button shown when middle items collapse under [`Breadcrumb::max_items`].
    Ellipsis,
}

impl Part for BreadcrumbPart {
    fn name(&self) -> &str {
        match self {
            Self::Item => "item",
            Self::Current => "current",
            Self::Separator => "separator",
            Self::Icon => "icon",
            Self::Ellipsis => "ellipsis",
        }
    }
}

/// Visual separator placed between consecutive [`Breadcrumb`] segments.
#[derive(Clone, Debug, Default)]
pub enum BreadcrumbSeparator {
    /// Right-pointing chevron icon (`BuiltinIcon::ChevronRight`, default).
    #[default]
    Chevron,
    /// Forward slash `/` separator text.
    Slash,
    /// Custom literal text separator (for example `">"` or `"•"`).
    Text(SharedString),
    /// Custom vector or built-in icon separator.
    Icon(IconSource),
}

/// Single entry in a [`Breadcrumb`] trail.
#[derive(Clone, Debug)]
pub struct BreadcrumbItem {
    /// Stable identifier passed to [`Breadcrumb::on_navigate`].
    pub id: SharedString,
    /// Visible label text for this crumb.
    pub label: SharedString,
    /// Optional leading icon.
    pub icon: Option<IconSource>,
    /// Disables navigation for this specific crumb.
    pub disabled: bool,
    /// Marks this crumb as the non-interactive active destination.
    pub current: bool,
}

impl BreadcrumbItem {
    /// Creates a breadcrumb item with `id` and display `label`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            disabled: false,
            current: false,
        }
    }

    /// Attaches a leading icon before the item label.
    pub fn icon(mut self, icon: impl Into<IconSource>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// Disables activation on this individual item.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Explicitly marks this item as the current destination.
    pub fn current(mut self, current: bool) -> Self {
        self.current = current;
        self
    }
}

#[derive(Clone)]
enum BreadcrumbItemsSource {
    Static(Rc<[BreadcrumbItem]>),
    Reactive(Signal<Vec<BreadcrumbItem>>),
}

/// Static or reactive item sequence accepted by [`Breadcrumb::new`].
#[derive(Clone)]
pub struct BreadcrumbItems(BreadcrumbItemsSource);

impl BreadcrumbItems {
    fn read(&self, r: &ReadContext<'_>) -> Result<Rc<[BreadcrumbItem]>> {
        Ok(match &self.0 {
            BreadcrumbItemsSource::Static(items) => Rc::clone(items),
            BreadcrumbItemsSource::Reactive(sig) => Rc::from(r.read(*sig)?.as_slice()),
        })
    }

    fn read_in(&self, cx: &Context<'_>) -> Result<Rc<[BreadcrumbItem]>> {
        Ok(match &self.0 {
            BreadcrumbItemsSource::Static(items) => Rc::clone(items),
            BreadcrumbItemsSource::Reactive(sig) => Rc::from(cx.read(*sig)?.as_slice()),
        })
    }
}

/// Conversions into [`BreadcrumbItems`] accepted by [`Breadcrumb::new`].
pub trait IntoBreadcrumbItems {
    /// Converts `self` into a static or reactive breadcrumb item source.
    fn into_breadcrumb_items(self) -> BreadcrumbItems;
}

impl IntoBreadcrumbItems for BreadcrumbItems {
    fn into_breadcrumb_items(self) -> BreadcrumbItems {
        self
    }
}

impl IntoBreadcrumbItems for Vec<BreadcrumbItem> {
    fn into_breadcrumb_items(self) -> BreadcrumbItems {
        BreadcrumbItems(BreadcrumbItemsSource::Static(Rc::from(self)))
    }
}

impl IntoBreadcrumbItems for &[BreadcrumbItem] {
    fn into_breadcrumb_items(self) -> BreadcrumbItems {
        BreadcrumbItems(BreadcrumbItemsSource::Static(Rc::from(self)))
    }
}

impl<const N: usize> IntoBreadcrumbItems for [BreadcrumbItem; N] {
    fn into_breadcrumb_items(self) -> BreadcrumbItems {
        BreadcrumbItems(BreadcrumbItemsSource::Static(Rc::from(self)))
    }
}

impl IntoBreadcrumbItems for Rc<[BreadcrumbItem]> {
    fn into_breadcrumb_items(self) -> BreadcrumbItems {
        BreadcrumbItems(BreadcrumbItemsSource::Static(self))
    }
}

impl IntoBreadcrumbItems for Signal<Vec<BreadcrumbItem>> {
    fn into_breadcrumb_items(self) -> BreadcrumbItems {
        BreadcrumbItems(BreadcrumbItemsSource::Reactive(self))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CollapsedBreadcrumbs {
    leading: Range<usize>,
    collapsed: Range<usize>,
    trailing: Range<usize>,
}

fn collapse_breadcrumb_indices(
    total: usize,
    max_items: Option<usize>,
    before: usize,
    after: Option<usize>,
) -> CollapsedBreadcrumbs {
    if total == 0 {
        return CollapsedBreadcrumbs {
            leading: 0..0,
            collapsed: 0..0,
            trailing: 0..0,
        };
    }
    let Some(max) = max_items else {
        return CollapsedBreadcrumbs {
            leading: 0..total,
            collapsed: 0..0,
            trailing: total..total,
        };
    };
    if max < 2 || total <= max {
        return CollapsedBreadcrumbs {
            leading: 0..total,
            collapsed: 0..0,
            trailing: total..total,
        };
    }

    let before_count = before.max(1).min(max - 1);
    let after_count = after.unwrap_or(max - before_count).max(1).min(total);
    if before_count + after_count >= total {
        return CollapsedBreadcrumbs {
            leading: 0..total,
            collapsed: 0..0,
            trailing: total..total,
        };
    }

    let tail_start = total - after_count;
    CollapsedBreadcrumbs {
        leading: 0..before_count,
        collapsed: before_count..tail_start,
        trailing: tail_start..total,
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum SegmentKey {
    Item {
        id: SharedString,
        label: SharedString,
        index: usize,
        is_first: bool,
        is_current: bool,
        disabled: bool,
        has_icon: bool,
    },
    Ellipsis {
        is_first: bool,
        range_start: usize,
        range_end: usize,
        collapsed: Vec<(SharedString, SharedString, bool)>,
    },
}

#[derive(Clone, Debug, PartialEq)]
struct SegmentChrome {
    container_gap: Pixels,
    opacity: f32,
    sep_size: Pixels,
    sep_fg: Rgba,
    icon_size: Pixels,
    animations_enabled: bool,
}

impl SegmentChrome {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            container_gap: px(4.0),
            opacity: 1.0,
            sep_size: px(12.0),
            sep_fg: err,
            icon_size: px(14.0),
            animations_enabled: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct ItemVisual {
    height: Length,
    min_width: Length,
    padding_right: Pixels,
    padding_left: Pixels,
    gap: Pixels,
    radius: AbsoluteLength,
    bg: Fill,
    fg: Rgba,
    font_size: Pixels,
    font_weight: u16,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
}

impl ItemVisual {
    fn error_fallback() -> Self {
        let err = rgb(0xb91c1c);
        Self {
            height: Length::from(px(26.0)),
            min_width: Length::Auto,
            padding_right: px(6.0),
            padding_left: px(6.0),
            gap: px(5.0),
            radius: px(6.0).into(),
            bg: Fill::Solid(Rgba::new(0, 0, 0, 0)),
            fg: err,
            font_size: px(13.5),
            font_weight: 400,
            opacity: 1.0,
            outline_style: BorderStyle::None,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: Rgba::new(0, 0, 0, 0),
        }
    }
}

fn breadcrumb_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(2.0))
                .part(PartName("item".into()), |s| {
                    s.h(px(22.0)).px(px(5.0)).text_size(px(12.0))
                })
                .part(PartName("current".into()), |s| {
                    s.h(px(22.0)).px(px(5.0)).text_size(px(12.0))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.h(px(22.0)).min_w(px(22.0)).text_size(px(12.0))
                })
                .part(PartName("separator".into()), |s| s.text_size(px(11.0)))
                .part(PartName("icon".into()), |s| s.w(px(12.0)).h(px(12.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(6.0))
                .part(PartName("item".into()), |s| {
                    s.h(px(30.0)).px(px(8.0)).text_size(px(14.5))
                })
                .part(PartName("current".into()), |s| {
                    s.h(px(30.0)).px(px(8.0)).text_size(px(14.5))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.h(px(30.0)).min_w(px(30.0)).text_size(px(14.0))
                })
                .part(PartName("separator".into()), |s| s.text_size(px(13.5)))
                .part(PartName("icon".into()), |s| s.w(px(16.0)).h(px(16.0))),
        ),
    }
}

#[derive(Clone)]
struct BreadcrumbStyleConfig {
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

impl BreadcrumbStyleConfig {
    fn compute_chrome(&self, r: &ReadContext<'_>, disabled: bool) -> Result<SegmentChrome> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<SegmentChrome, StyleError> {
            let recipe = state.styles.recipe("breadcrumb")?;
            if recipe
                .parts
                .iter()
                .any(|part| !BREADCRUMB_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "breadcrumb.parts",
                    "unsupported breadcrumb part",
                ));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                BREADCRUMB_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, BREADCRUMB_PARTS)?;
            }

            let states = build_state_selector(disabled, false, false, false, false, false);
            let root = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                None,
            )?;
            let sep = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("separator"),
            )?;
            let icon = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some("icon"),
            )?;

            Ok(SegmentChrome {
                container_gap: resolved_px(&root.gap, 4.0),
                opacity: resolved_opacity(&root.opacity, 1.0),
                sep_size: resolved_px(&sep.font_size, 12.0),
                sep_fg: resolved_color(&sep.foreground, rgb(0x626c7b)),
                icon_size: resolved_px(&icon.width, 14.0),
                animations_enabled: !state.reduced_motion,
            })
        };

        Ok(build().unwrap_or_else(|_| SegmentChrome::error_fallback()))
    }

    #[allow(clippy::too_many_arguments)]
    fn compute_part(
        &self,
        r: &ReadContext<'_>,
        part: &'static str,
        disabled: bool,
        hovered: bool,
        pressed: bool,
        focus_visible: bool,
    ) -> Result<ItemVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<ItemVisual, StyleError> {
            let recipe = state.styles.recipe("breadcrumb")?;
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            let states = build_state_selector(
                disabled,
                !disabled && hovered,
                !disabled && pressed,
                !disabled && focus_visible,
                false,
                false,
            );
            let style = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &states,
                Some(part),
            )?;

            let transparent = Rgba::new(0, 0, 0, 0);
            let (outline_style, outline_width, outline_offset, outline_color) =
                focus_ring(focus_visible, disabled, &style.focus_ring_color);

            Ok(ItemVisual {
                height: match style.height {
                    crate::style::Resolved::Value(h) => Length::from(h),
                    _ => Length::from(px(26.0)),
                },
                min_width: match style.min_width {
                    crate::style::Resolved::Value(w) => Length::from(w),
                    _ => Length::Auto,
                },
                padding_right: resolved_px(&style.padding_right, 6.0),
                padding_left: resolved_px(&style.padding_left, 6.0),
                gap: resolved_px(&style.gap, 5.0),
                radius: resolved_px(&style.radius, 6.0).into(),
                bg: resolved_background(&style, transparent),
                fg: resolved_color(&style.foreground, rgb(0x505866)),
                font_size: resolved_px(&style.font_size, 13.5),
                font_weight: style.font_weight.unwrap_or(400),
                opacity: resolved_opacity(&style.opacity, 1.0),
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
            })
        };

        Ok(build().unwrap_or_else(|_| ItemVisual::error_fallback()))
    }
}

fn render_separator(
    sep: &BreadcrumbSeparator,
    chrome: Signal<SegmentChrome>,
    icons: &WidgetIcons,
    cx: &mut Context<'_>,
) -> AnyElement {
    let sep_fg = cx
        .derived(move |r| Ok(r.read(chrome)?.sep_fg))
        .expect("breadcrumb sep fg");
    match sep {
        BreadcrumbSeparator::Chevron => icons.resolve(BuiltinIcon::ChevronRight).render(
            &IconContext {
                size: Property::from_signal(chrome, |c| Length::from(c.sep_size)),
                color: sep_fg,
            },
            cx,
        ),
        BreadcrumbSeparator::Icon(source) => source.render(
            &IconContext {
                size: Property::from_signal(chrome, |c| Length::from(c.sep_size)),
                color: sep_fg,
            },
            cx,
        ),
        BreadcrumbSeparator::Slash => text("/")
            .whitespace_nowrap()
            .text_size(Property::from_signal(chrome, |c| {
                AbsoluteLength::from(c.sep_size)
            }))
            .text_color(Property::from_signal(chrome, |c| c.sep_fg))
            .into_element(),
        BreadcrumbSeparator::Text(label) => text(label.clone())
            .whitespace_nowrap()
            .text_size(Property::from_signal(chrome, |c| {
                AbsoluteLength::from(c.sep_size)
            }))
            .text_color(Property::from_signal(chrome, |c| c.sep_fg))
            .into_element(),
    }
}

/// Hierarchical path navigation trail supporting dynamic items and automatic middle collapsing.
#[derive(Clone)]
pub struct Breadcrumb {
    items: BreadcrumbItems,
    separator: BreadcrumbSeparator,
    max_items: Option<usize>,
    items_before_collapse: usize,
    items_after_collapse: Option<usize>,
    on_navigate: Option<NavigateCallback>,
    accessible_label: Property<SharedString>,
    disabled: Property<bool>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl Breadcrumb {
    /// Creates a breadcrumb navigation trail from static or reactive items.
    pub fn new(items: impl IntoBreadcrumbItems) -> Self {
        Self {
            items: items.into_breadcrumb_items(),
            separator: BreadcrumbSeparator::Chevron,
            max_items: None,
            items_before_collapse: 1,
            items_after_collapse: None,
            on_navigate: None,
            accessible_label: Property::from(SharedString::from_static("Breadcrumb")),
            disabled: Property::from(false),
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

    /// Configures the separator glyph or text rendered between segments.
    pub fn separator(mut self, separator: BreadcrumbSeparator) -> Self {
        self.separator = separator;
        self
    }

    /// Collapses middle items into an ellipsis overflow menu when total count exceeds `max_items` (`>= 2`).
    pub fn max_items(mut self, max_items: usize) -> Self {
        self.max_items = Some(max_items);
        self
    }

    /// Sets how many leading items remain visible before the ellipsis trigger (`1` by default).
    pub fn items_before_collapse(mut self, count: usize) -> Self {
        self.items_before_collapse = count.max(1);
        self
    }

    /// Sets how many trailing items remain visible after the ellipsis trigger.
    pub fn items_after_collapse(mut self, count: usize) -> Self {
        self.items_after_collapse = Some(count.max(1));
        self
    }

    /// Registers a navigation callback invoked with the activated item's `id`.
    pub fn on_navigate(
        mut self,
        callback: impl Fn(SharedString, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_navigate = Some(Rc::new(callback));
        self
    }

    /// Sets the accessible label on the navigation landmark container (defaults to `"Breadcrumb"`).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Disables navigation across all items and the overflow trigger.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Selects a preset control size (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named recipe variant (`"default"` or `"subtle"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetIcons`] set for this breadcrumb.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Pins this breadcrumb to a fixed [`MaterialMode`].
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

    /// Validates this breadcrumb's scopes, instance style patch, and optional variant.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "breadcrumb",
            BREADCRUMB_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Breadcrumb {
    type Part = BreadcrumbPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

impl Render for Breadcrumb {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("breadcrumb disabled signal");

        let cfg = BreadcrumbStyleConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes,
            variant: self.variant,
            size_layer: self.size.and_then(breadcrumb_size_patch),
            instance_patch: self.style,
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };

        let chrome = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute_chrome(r, *r.read(is_disabled)?)
            })
            .expect("breadcrumb chrome signal");

        let items_source = self.items;
        let max_items = self.max_items;
        let before_collapse = self.items_before_collapse;
        let after_collapse = self.items_after_collapse;

        let segment_keys = cx
            .derived({
                let items_source = items_source.clone();
                move |r| {
                    let items = items_source.read(r)?;
                    let explicit_current = items.iter().any(|item| item.current);
                    let ranges = collapse_breadcrumb_indices(
                        items.len(),
                        max_items,
                        before_collapse,
                        after_collapse,
                    );
                    let mut keys = Vec::new();
                    let push_item = |out: &mut Vec<SegmentKey>, idx: usize| {
                        let item = &items[idx];
                        let is_current = if explicit_current {
                            item.current
                        } else {
                            idx + 1 == items.len()
                        };
                        out.push(SegmentKey::Item {
                            id: item.id.clone(),
                            label: item.label.clone(),
                            index: idx,
                            is_first: out.is_empty(),
                            is_current,
                            disabled: item.disabled,
                            has_icon: item.icon.is_some(),
                        });
                    };

                    for idx in ranges.leading {
                        push_item(&mut keys, idx);
                    }
                    if !ranges.collapsed.is_empty() {
                        let start = ranges.collapsed.start;
                        let end = ranges.collapsed.end;
                        let collapsed = items[start..end]
                            .iter()
                            .map(|item| (item.id.clone(), item.label.clone(), item.disabled))
                            .collect();
                        keys.push(SegmentKey::Ellipsis {
                            is_first: keys.is_empty(),
                            range_start: start,
                            range_end: end,
                            collapsed,
                        });
                    }
                    for idx in ranges.trailing {
                        push_item(&mut keys, idx);
                    }
                    Ok(keys)
                }
            })
            .expect("breadcrumb segment keys");

        let anim_duration = cx
            .read(chrome)
            .map(|c| {
                if c.animations_enabled {
                    Duration::from_millis(120)
                } else {
                    Duration::ZERO
                }
            })
            .unwrap_or(Duration::ZERO);
        let timing = Transition::new(anim_duration).ease_out();

        let separator = self.separator;
        let on_navigate = self.on_navigate;

        let list = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(Property::from_signal(chrome, |c| {
                AbsoluteLength::from(c.container_gap)
            }))
            .opacity(Property::from_signal(chrome, |c| c.opacity))
            .role(Role::List)
            .keyed_children(segment_keys, {
                let cfg = cfg.clone();
                let items_source = items_source.clone();
                let resolved_icons = Rc::clone(&resolved_icons);
                let separator = separator.clone();
                let on_navigate = on_navigate.clone();
                let disabled_prop = disabled_prop.clone();
                move |seg| {
                    let cfg = cfg.clone();
                    let items_source = items_source.clone();
                    let resolved_icons = Rc::clone(&resolved_icons);
                    let separator = separator.clone();
                    let on_navigate = on_navigate.clone();
                    let disabled_prop = disabled_prop.clone();
                    let seg = seg.clone();

                    component(move |cx| {
                        let mut wrapper = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(Property::from_signal(chrome, |c| {
                                AbsoluteLength::from(c.container_gap)
                            }))
                            .role(Role::ListItem);

                        let is_first = match &seg {
                            SegmentKey::Item { is_first, .. } => *is_first,
                            SegmentKey::Ellipsis { is_first, .. } => *is_first,
                        };
                        if !is_first {
                            wrapper = wrapper.child(render_separator(
                                &separator,
                                chrome,
                                &resolved_icons,
                                cx,
                            ));
                        }

                        match seg {
                            SegmentKey::Item {
                                id,
                                label,
                                index,
                                is_current,
                                disabled: item_disabled,
                                ..
                            } => {
                                let items_snapshot =
                                    items_source.read_in(cx).unwrap_or_else(|_| Rc::from([]));
                                let item_icon = items_snapshot
                                    .get(index)
                                    .and_then(|entry| entry.icon.clone());

                                if is_current {
                                    let current_vis = cx
                                        .derived({
                                            let cfg = cfg.clone();
                                            move |r| {
                                                let disabled = *r.read(is_disabled)?;
                                                cfg.compute_part(
                                                    r,
                                                    "current",
                                                    disabled || item_disabled,
                                                    false,
                                                    false,
                                                    false,
                                                )
                                            }
                                        })
                                        .expect("breadcrumb current visual");
                                    let fg_sig = cx
                                        .derived(move |r| Ok(r.read(current_vis)?.fg))
                                        .expect("breadcrumb current fg");
                                    let icon_el = item_icon.map(|source| {
                                        source.render(
                                            &IconContext {
                                                size: Property::from_signal(chrome, |c| {
                                                    Length::from(c.icon_size)
                                                }),
                                                color: fg_sig,
                                            },
                                            cx,
                                        )
                                    });
                                    wrapper = wrapper.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .h(Property::from_signal(current_vis, |v| v.height))
                                            .pr(Property::from_signal(current_vis, |v| {
                                                AbsoluteLength::from(v.padding_right)
                                            }))
                                            .pl(Property::from_signal(current_vis, |v| {
                                                AbsoluteLength::from(v.padding_left)
                                            }))
                                            .gap(Property::from_signal(current_vis, |v| {
                                                AbsoluteLength::from(v.gap)
                                            }))
                                            .rounded(Property::from_signal(current_vis, |v| {
                                                v.radius
                                            }))
                                            .bg(Property::from_signal(current_vis, |v| {
                                                Background::Fixed(v.bg.clone())
                                            }))
                                            .opacity(Property::from_signal(current_vis, |v| {
                                                v.opacity
                                            }))
                                            .role(Role::Label)
                                            .label(label.clone())
                                            .when_some(icon_el, |d, el| d.child(el))
                                            .child(
                                                text(label)
                                                    .whitespace_nowrap()
                                                    .text_color(Property::from_signal(
                                                        current_vis,
                                                        |v| v.fg,
                                                    ))
                                                    .text_size(Property::from_signal(
                                                        current_vis,
                                                        |v| AbsoluteLength::from(v.font_size),
                                                    ))
                                                    .font_weight(Property::from_signal(
                                                        current_vis,
                                                        |v| v.font_weight,
                                                    )),
                                            ),
                                    );
                                } else {
                                    let hovered = cx.signal(false);
                                    let pressed = cx.signal(false);
                                    let focus_visible = cx.signal(false);
                                    let item_disabled_sig = cx
                                        .derived(
                                            move |r| Ok(*r.read(is_disabled)? || item_disabled),
                                        )
                                        .expect("breadcrumb item disabled");
                                    let item_vis = cx
                                        .derived({
                                            let cfg = cfg.clone();
                                            move |r| {
                                                let disabled = *r.read(item_disabled_sig)?;
                                                cfg.compute_part(
                                                    r,
                                                    "item",
                                                    disabled,
                                                    *r.read(hovered)?,
                                                    *r.read(pressed)?,
                                                    *r.read(focus_visible)?,
                                                )
                                            }
                                        })
                                        .expect("breadcrumb item visual");
                                    let fg_sig = cx
                                        .derived(move |r| Ok(r.read(item_vis)?.fg))
                                        .expect("breadcrumb item fg");
                                    let icon_el = item_icon.map(|source| {
                                        source.render(
                                            &IconContext {
                                                size: Property::from_signal(chrome, |c| {
                                                    Length::from(c.icon_size)
                                                }),
                                                color: fg_sig,
                                            },
                                            cx,
                                        )
                                    });
                                    let item_id = id;
                                    let press = Pressable::new({
                                        let on_navigate = on_navigate.clone();
                                        move |cx| {
                                            if *cx.read(item_disabled_sig)? {
                                                return Ok(());
                                            }
                                            if let Some(cb) = &on_navigate {
                                                cb(item_id.clone(), cx)?;
                                            }
                                            Ok(())
                                        }
                                    })
                                    .pressed_signal(pressed);

                                    wrapper = wrapper.child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .h(Property::from_signal(item_vis, |v| v.height))
                                            .pr(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.padding_right)
                                            }))
                                            .pl(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.padding_left)
                                            }))
                                            .gap(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.gap)
                                            }))
                                            .rounded(Property::from_signal(item_vis, |v| v.radius))
                                            .bg(Property::from_signal(item_vis, |v| {
                                                Background::Fixed(v.bg.clone())
                                            }))
                                            .opacity(Property::from_signal(item_vis, |v| v.opacity))
                                            .outline_style(Property::from_signal(item_vis, |v| {
                                                v.outline_style
                                            }))
                                            .outline_width(Property::from_signal(item_vis, |v| {
                                                v.outline_width
                                            }))
                                            .outline_offset(Property::from_signal(item_vis, |v| {
                                                v.outline_offset
                                            }))
                                            .outline_color(Property::from_signal(item_vis, |v| {
                                                v.outline_color
                                            }))
                                            .transition(
                                                [
                                                    TransitionProperty::BackgroundColor,
                                                    TransitionProperty::Opacity,
                                                    TransitionProperty::OutlineColor,
                                                ],
                                                timing,
                                            )
                                            .cursor(Property::from_signal(
                                                item_disabled_sig,
                                                |&d| {
                                                    if d {
                                                        Cursor::NotAllowed
                                                    } else {
                                                        Cursor::Pointer
                                                    }
                                                },
                                            ))
                                            .role(Role::Button)
                                            .label(label.clone())
                                            .disabled(item_disabled_sig)
                                            .tab_stop(Property::from_signal(
                                                item_disabled_sig,
                                                |&d| !d,
                                            ))
                                            .on_hover(move |entered, cx| cx.set(hovered, entered))
                                            .on_focus_visible(move |visible, cx| {
                                                cx.set(focus_visible, visible)
                                            })
                                            .pressable(press)
                                            .when_some(icon_el, |d, el| d.child(el))
                                            .child(
                                                text(label)
                                                    .whitespace_nowrap()
                                                    .text_color(Property::from_signal(
                                                        item_vis,
                                                        |v| v.fg,
                                                    ))
                                                    .text_size(Property::from_signal(
                                                        item_vis,
                                                        |v| AbsoluteLength::from(v.font_size),
                                                    ))
                                                    .font_weight(Property::from_signal(
                                                        item_vis,
                                                        |v| v.font_weight,
                                                    )),
                                            ),
                                    );
                                }
                            }
                            SegmentKey::Ellipsis {
                                range_start,
                                range_end,
                                collapsed,
                                ..
                            } => {
                                let items_snapshot =
                                    items_source.read_in(cx).unwrap_or_else(|_| Rc::from([]));
                                let mut menu_items = Vec::with_capacity(collapsed.len());
                                for (offset, (item_id, item_label, item_disabled)) in
                                    collapsed.into_iter().enumerate()
                                {
                                    let nav_id = item_id;
                                    let on_nav = on_navigate.clone();
                                    let mut entry = MenuItem::action(item_label, move |cx| {
                                        if let Some(cb) = &on_nav {
                                            cb(nav_id.clone(), cx)?;
                                        }
                                        Ok(())
                                    })
                                    .disabled(item_disabled);
                                    if let Some(icon) = items_snapshot
                                        .get(range_start.saturating_add(offset))
                                        .filter(|_| range_start + offset < range_end)
                                        .and_then(|src| src.icon.clone())
                                    {
                                        entry = entry.icon(icon);
                                    }
                                    menu_items.push(entry);
                                }

                                let cfg_btn = cfg.clone();
                                let disabled_menu = disabled_prop.clone();
                                let ellipsis_menu =
                                    DropdownMenu::custom(menu_items, move |trigger| {
                                        component(move |cx| {
                                            let hovered = cx.signal(false);
                                            let pressed = cx.signal(false);
                                            let focus_visible = cx.signal(false);
                                            let open_sig = trigger.open();
                                            let btn_vis = cx
                                                .derived({
                                                    let cfg_btn = cfg_btn.clone();
                                                    move |r| {
                                                        let disabled = *r.read(is_disabled)?;
                                                        let active = *r.read(pressed)?
                                                            || *r.read(open_sig)?;
                                                        cfg_btn.compute_part(
                                                            r,
                                                            "ellipsis",
                                                            disabled,
                                                            *r.read(hovered)?,
                                                            active,
                                                            *r.read(focus_visible)?,
                                                        )
                                                    }
                                                })
                                                .expect("breadcrumb ellipsis visual");

                                            let press = Pressable::new({
                                                let trigger = trigger.clone();
                                                move |cx| {
                                                    if *cx.read(is_disabled)? {
                                                        return Ok(());
                                                    }
                                                    trigger.toggle(cx)
                                                }
                                            })
                                            .pressed_signal(pressed);

                                            div()
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .justify_center()
                                                .h(Property::from_signal(btn_vis, |v| v.height))
                                                .min_w(Property::from_signal(btn_vis, |v| {
                                                    v.min_width
                                                }))
                                                .pr(Property::from_signal(btn_vis, |v| {
                                                    AbsoluteLength::from(v.padding_right)
                                                }))
                                                .pl(Property::from_signal(btn_vis, |v| {
                                                    AbsoluteLength::from(v.padding_left)
                                                }))
                                                .rounded(Property::from_signal(btn_vis, |v| {
                                                    v.radius
                                                }))
                                                .bg(Property::from_signal(btn_vis, |v| {
                                                    Background::Fixed(v.bg.clone())
                                                }))
                                                .opacity(Property::from_signal(btn_vis, |v| {
                                                    v.opacity
                                                }))
                                                .outline_style(Property::from_signal(
                                                    btn_vis,
                                                    |v| v.outline_style,
                                                ))
                                                .outline_width(Property::from_signal(
                                                    btn_vis,
                                                    |v| v.outline_width,
                                                ))
                                                .outline_offset(Property::from_signal(
                                                    btn_vis,
                                                    |v| v.outline_offset,
                                                ))
                                                .outline_color(Property::from_signal(
                                                    btn_vis,
                                                    |v| v.outline_color,
                                                ))
                                                .cursor(Property::from_signal(is_disabled, |&d| {
                                                    if d {
                                                        Cursor::NotAllowed
                                                    } else {
                                                        Cursor::Pointer
                                                    }
                                                }))
                                                .role(Role::Button)
                                                .label("More breadcrumbs")
                                                .expanded(Property::from_signal(open_sig, |&o| o))
                                                .disabled(is_disabled)
                                                .tab_stop(Property::from_signal(
                                                    is_disabled,
                                                    |&d| !d,
                                                ))
                                                .on_hover(move |entered, cx| {
                                                    cx.set(hovered, entered)
                                                })
                                                .on_focus_visible(move |visible, cx| {
                                                    cx.set(focus_visible, visible)
                                                })
                                                .pressable(press)
                                                .child(
                                                    text("...")
                                                        .whitespace_nowrap()
                                                        .text_color(Property::from_signal(
                                                            btn_vis,
                                                            |v| v.fg,
                                                        ))
                                                        .text_size(Property::from_signal(
                                                            btn_vis,
                                                            |v| AbsoluteLength::from(v.font_size),
                                                        ))
                                                        .font_weight(Property::from_signal(
                                                            btn_vis,
                                                            |v| v.font_weight,
                                                        )),
                                                )
                                        })
                                    })
                                    .disabled(disabled_menu)
                                    .theme(cfg.runtime);

                                wrapper = wrapper.child(ellipsis_menu);
                            }
                        }

                        wrapper
                    })
                }
            });

        div()
            .role(Role::Region)
            .label(self.accessible_label)
            .child(list)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_breadcrumb_indices_handles_empty_short_and_boundary_lists() {
        assert_eq!(
            collapse_breadcrumb_indices(0, Some(3), 1, None),
            CollapsedBreadcrumbs {
                leading: 0..0,
                collapsed: 0..0,
                trailing: 0..0,
            }
        );
        assert_eq!(
            collapse_breadcrumb_indices(4, None, 1, None),
            CollapsedBreadcrumbs {
                leading: 0..4,
                collapsed: 0..0,
                trailing: 4..4,
            }
        );
        assert_eq!(
            collapse_breadcrumb_indices(4, Some(4), 1, None),
            CollapsedBreadcrumbs {
                leading: 0..4,
                collapsed: 0..0,
                trailing: 4..4,
            }
        );
        assert_eq!(
            collapse_breadcrumb_indices(5, Some(1), 1, None),
            CollapsedBreadcrumbs {
                leading: 0..5,
                collapsed: 0..0,
                trailing: 5..5,
            }
        );
    }

    #[test]
    fn collapse_breadcrumb_indices_splits_leading_collapsed_and_trailing() {
        // 6 items with max 4, default before=1 => leading 0..1, collapsed 1..3, trailing 3..6.
        assert_eq!(
            collapse_breadcrumb_indices(6, Some(4), 1, None),
            CollapsedBreadcrumbs {
                leading: 0..1,
                collapsed: 1..3,
                trailing: 3..6,
            }
        );
        // Custom before=2, after=2 on 7 items => collapsed 2..5.
        assert_eq!(
            collapse_breadcrumb_indices(7, Some(5), 2, Some(2)),
            CollapsedBreadcrumbs {
                leading: 0..2,
                collapsed: 2..5,
                trailing: 5..7,
            }
        );
        // Before/after meeting total collapses nothing.
        assert_eq!(
            collapse_breadcrumb_indices(4, Some(3), 2, Some(2)),
            CollapsedBreadcrumbs {
                leading: 0..4,
                collapsed: 0..0,
                trailing: 4..4,
            }
        );
    }
}
