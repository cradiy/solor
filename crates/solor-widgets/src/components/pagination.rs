//! Page navigation bar ([`Pagination`]) with windowed page numbers, ellipsis jumps,
//! page-size selector, quick jumper, item-range summary, and compact simple mode.
use std::{collections::HashSet, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, IntoElement, Length, Pixels, Pressable, ReadContext,
    Render, Rgba, SharedString, Signal, Styled, Transition, TransitionProperty, component, div, px,
    rgb,
    semantics::Role,
    style::{Background, BorderStyle, Cursor, Property},
    text,
};

use super::{
    NumberInput, NumberStepperStyle, Select, SelectOption,
    shared::{
        PatchValidationCache, build_resolve_context, build_state_selector, focus_ring,
        read_dynamic_style, resolve_material_mode, resolve_with_layers, resolved_background,
        resolved_color, resolved_opacity, resolved_px, validate_component_style,
    },
};
use crate::{
    icon::{BuiltinIcon, IconContext, WidgetIcons, resolve_icons},
    style::{MaterialMode, Part, PartName, Resolved, StylePatch, WidgetStyled},
    theme::{
        ControlSize, MaterialPreference, ResolveContext, StyleError, ThemeRuntime, ThemeScope,
        resolve_runtime, resolve_scope_stack,
    },
};

type PageChangeCallback = Rc<dyn Fn(usize, &mut Context<'_>) -> Result<()>>;
type PageSizeChangeCallback = Rc<dyn Fn(usize, usize, &mut Context<'_>) -> Result<()>>;
type TotalFormatter = Rc<dyn Fn(PaginationSummary) -> SharedString>;

const PAGINATION_PARTS: &[&str] = &["item", "active_item", "nav_button", "ellipsis", "summary"];

/// Sub-part selectors exposed by [`Pagination`] through [`WidgetStyled::part`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PaginationPart {
    /// Inactive numbered page button.
    Item,
    /// Currently selected numbered page button.
    ActiveItem,
    /// Previous, next, first, or last navigation icon button.
    NavButton,
    /// Collapsed range jump trigger (`•••`).
    Ellipsis,
    /// Item-range summary or quick-jumper helper text.
    Summary,
}

impl Part for PaginationPart {
    fn name(&self) -> &str {
        match self {
            Self::Item => "item",
            Self::ActiveItem => "active_item",
            Self::NavButton => "nav_button",
            Self::Ellipsis => "ellipsis",
            Self::Summary => "summary",
        }
    }
}

/// Current pagination range snapshot passed to [`Pagination::total_formatter`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaginationSummary {
    /// Clamped 1-based current page index.
    pub page: usize,
    /// Active number of items per page (`>= 1`).
    pub page_size: usize,
    /// Total item count configured via [`Pagination::from_items`] (`0` when created from page count).
    pub total_items: usize,
    /// Computed total number of pages (`>= 1`).
    pub total_pages: usize,
    /// 1-based inclusive start item index on the current page (`0` when `total_items == 0`).
    pub start_item: usize,
    /// 1-based inclusive end item index on the current page (`0` when `total_items == 0`).
    pub end_item: usize,
}

/// Two-way or read-only reactive binding for [`Pagination`] numeric state.
#[derive(Clone)]
pub enum PaginationBinding {
    /// Two-way writable reactive signal updated on user interaction.
    Signal(Signal<usize>),
    /// Read-only reactive property where updates must be driven via callbacks.
    ReadOnly(Property<usize>),
}

impl From<Signal<usize>> for PaginationBinding {
    fn from(signal: Signal<usize>) -> Self {
        Self::Signal(signal)
    }
}

impl From<Property<usize>> for PaginationBinding {
    fn from(property: Property<usize>) -> Self {
        Self::ReadOnly(property)
    }
}

impl From<usize> for PaginationBinding {
    fn from(value: usize) -> Self {
        Self::ReadOnly(Property::from(value))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum PaginationSlot {
    Page(usize),
    EllipsisPrev,
    EllipsisNext,
}

#[derive(Clone, Copy, Debug)]
enum NavDirection {
    First,
    Prev,
    Next,
    Last,
}

pub(crate) fn compute_summary(
    page: usize,
    page_size: usize,
    total_items: usize,
    total_pages: usize,
) -> PaginationSummary {
    let total_pages = total_pages.max(1);
    let page_size = page_size.max(1);
    let page = page.clamp(1, total_pages);
    let (start_item, end_item) = if total_items == 0 {
        (0, 0)
    } else {
        let start = (page - 1).saturating_mul(page_size).saturating_add(1);
        let start = start.min(total_items);
        let end = page.saturating_mul(page_size).min(total_items);
        (start, end)
    };
    PaginationSummary {
        page,
        page_size,
        total_items,
        total_pages,
        start_item,
        end_item,
    }
}

pub(crate) fn compute_pagination_slots(
    current_page: usize,
    total_pages: usize,
    sibling_count: usize,
    boundary_count: usize,
) -> Vec<PaginationSlot> {
    let total_pages = total_pages.max(1);
    let current = current_page.clamp(1, total_pages);

    let full_window = boundary_count
        .saturating_mul(2)
        .saturating_add(sibling_count.saturating_mul(2))
        .saturating_add(3);
    if total_pages <= full_window {
        return (1..=total_pages).map(PaginationSlot::Page).collect();
    }

    let start_end = boundary_count.min(total_pages);
    let end_start = if boundary_count == 0 {
        total_pages.saturating_add(1)
    } else {
        total_pages
            .saturating_sub(boundary_count)
            .saturating_add(1)
            .max(start_end.saturating_add(1))
    };

    let min_siblings_start = boundary_count.saturating_add(2);
    let max_siblings_start = total_pages
        .saturating_sub(boundary_count)
        .saturating_sub(sibling_count.saturating_mul(2))
        .saturating_sub(1);
    let siblings_start = current
        .saturating_sub(sibling_count)
        .min(max_siblings_start)
        .max(min_siblings_start);

    let min_siblings_end = boundary_count
        .saturating_add(sibling_count.saturating_mul(2))
        .saturating_add(2);
    let max_siblings_end = end_start.saturating_sub(2).max(min_siblings_end);
    let siblings_end = current
        .saturating_add(sibling_count)
        .max(min_siblings_end)
        .min(max_siblings_end)
        .min(total_pages);

    let mut slots = Vec::with_capacity(full_window + 2);
    for page in 1..=start_end {
        slots.push(PaginationSlot::Page(page));
    }

    if boundary_count == 0 {
        if siblings_start > 2 {
            slots.push(PaginationSlot::EllipsisPrev);
        } else if siblings_start == 2 {
            slots.push(PaginationSlot::Page(1));
        }
    } else if siblings_start > boundary_count.saturating_add(2) {
        slots.push(PaginationSlot::EllipsisPrev);
    } else if boundary_count.saturating_add(1) < end_start {
        slots.push(PaginationSlot::Page(boundary_count.saturating_add(1)));
    }

    for page in siblings_start..=siblings_end.min(end_start.saturating_sub(1)) {
        slots.push(PaginationSlot::Page(page));
    }

    if boundary_count == 0 {
        if total_pages.saturating_sub(siblings_end) > 1 {
            slots.push(PaginationSlot::EllipsisNext);
        } else if siblings_end.saturating_add(1) == total_pages {
            slots.push(PaginationSlot::Page(total_pages));
        }
    } else if end_start > siblings_end.saturating_add(2) {
        slots.push(PaginationSlot::EllipsisNext);
    } else if end_start > siblings_end.saturating_add(1) {
        slots.push(PaginationSlot::Page(end_start.saturating_sub(1)));
    }

    for page in end_start..=total_pages {
        slots.push(PaginationSlot::Page(page));
    }

    slots
}

fn ellipsis_jump_step(sibling_count: usize) -> usize {
    sibling_count.saturating_mul(2).saturating_add(3)
}

fn pagination_size_patch(size: ControlSize) -> Option<StylePatch> {
    match size {
        ControlSize::Sm => Some(
            StylePatch::default()
                .gap(px(4.0))
                .part(PartName("item".into()), |s| {
                    s.min_w(px(24.0))
                        .h(px(24.0))
                        .px(px(6.0))
                        .text_size(px(12.0))
                })
                .part(PartName("active_item".into()), |s| {
                    s.min_w(px(24.0))
                        .h(px(24.0))
                        .px(px(6.0))
                        .text_size(px(12.0))
                })
                .part(PartName("nav_button".into()), |s| {
                    s.w(px(24.0)).h(px(24.0)).text_size(px(12.0))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.min_w(px(22.0)).h(px(24.0)).text_size(px(12.0))
                })
                .part(PartName("summary".into()), |s| s.text_size(px(12.0))),
        ),
        ControlSize::Md => None,
        ControlSize::Lg => Some(
            StylePatch::default()
                .gap(px(8.0))
                .part(PartName("item".into()), |s| {
                    s.min_w(px(36.0))
                        .h(px(36.0))
                        .px(px(10.0))
                        .text_size(px(14.0))
                })
                .part(PartName("active_item".into()), |s| {
                    s.min_w(px(36.0))
                        .h(px(36.0))
                        .px(px(10.0))
                        .text_size(px(14.0))
                })
                .part(PartName("nav_button".into()), |s| {
                    s.w(px(36.0)).h(px(36.0)).text_size(px(14.0))
                })
                .part(PartName("ellipsis".into()), |s| {
                    s.min_w(px(32.0)).h(px(36.0)).text_size(px(14.0))
                })
                .part(PartName("summary".into()), |s| s.text_size(px(13.5))),
        ),
    }
}

fn control_height_for_size(size: ControlSize) -> Pixels {
    match size {
        ControlSize::Sm => px(24.0),
        ControlSize::Md => px(30.0),
        ControlSize::Lg => px(36.0),
    }
}

trait ReadAccess {
    fn get_usize(&self, sig: Signal<usize>) -> Result<usize>;
    fn get_usize_prop(&self, prop: &Property<usize>) -> Result<usize>;
}

impl ReadAccess for ReadContext<'_> {
    fn get_usize(&self, sig: Signal<usize>) -> Result<usize> {
        Ok(*self.read(sig)?)
    }

    fn get_usize_prop(&self, prop: &Property<usize>) -> Result<usize> {
        Ok(self.read_prop(prop)?)
    }
}

impl ReadAccess for Context<'_> {
    fn get_usize(&self, sig: Signal<usize>) -> Result<usize> {
        Ok(*self.read(sig)?)
    }

    fn get_usize_prop(&self, prop: &Property<usize>) -> Result<usize> {
        prop.read_in(self)
    }
}

#[derive(Clone, PartialEq)]
struct ChromeVisual {
    container_gap: Pixels,
    icon_size: Pixels,
    summary_fg: Rgba,
    summary_font_size: Pixels,
    opacity: f32,
    animations_enabled: bool,
}

#[derive(Clone, PartialEq)]
struct PartVisual {
    width: Length,
    min_width: Length,
    height: Length,
    padding_left: Pixels,
    padding_right: Pixels,
    gap: Pixels,
    radius: AbsoluteLength,
    border_width: AbsoluteLength,
    border_style: BorderStyle,
    border_color: Rgba,
    bg: solor::Fill,
    fg: Rgba,
    font_size: Pixels,
    font_weight: u16,
    opacity: f32,
    outline_style: BorderStyle,
    outline_width: AbsoluteLength,
    outline_offset: AbsoluteLength,
    outline_color: Rgba,
}

impl PartVisual {
    fn error_fallback() -> Self {
        let transparent = Rgba::new(0, 0, 0, 0);
        Self {
            width: Length::Auto,
            min_width: Length::from(px(30.0)),
            height: Length::from(px(30.0)),
            padding_left: px(6.0),
            padding_right: px(6.0),
            gap: px(4.0),
            radius: px(6.0).into(),
            border_width: px(1.0).into(),
            border_style: BorderStyle::Solid,
            border_color: rgb(0xd92d20),
            bg: solor::Fill::Solid(transparent),
            fg: rgb(0xd92d20),
            font_size: px(13.0),
            font_weight: 500,
            opacity: 1.0,
            outline_style: BorderStyle::Solid,
            outline_width: px(0.0).into(),
            outline_offset: px(0.0).into(),
            outline_color: transparent,
        }
    }
}

#[derive(Clone)]
struct PaginationConfig {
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

impl PaginationConfig {
    fn compute_chrome(&self, r: &ReadContext<'_>, disabled: bool) -> Result<ChromeVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<ChromeVisual, StyleError> {
            let recipe = state.styles.recipe("pagination")?;
            if recipe
                .parts
                .iter()
                .any(|part| !PAGINATION_PARTS.contains(&part.as_str()))
            {
                return Err(StyleError::new(
                    "pagination.parts",
                    "unsupported pagination part",
                ));
            }
            let context =
                build_resolve_context(state, &self.ancestor_scopes, &self.instance_scopes)?;
            self.validation_cache.validate(
                state.revision,
                &self.instance_patch,
                &context,
                PAGINATION_PARTS,
            )?;
            if let Some(dynamic) = dynamic_style {
                dynamic.validate(&context, PAGINATION_PARTS)?;
            }
            let root_states = build_state_selector(disabled, false, false, false, false, false);
            let root = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &root_states,
                None,
            )?;

            let summary = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &root_states,
                Some("summary"),
            )?;

            let nav = resolve_with_layers(
                recipe,
                self.variant.as_deref(),
                material_mode,
                self.size_layer.as_ref(),
                &self.instance_patch,
                dynamic_style,
                &context,
                &root_states,
                Some("nav_button"),
            )?;
            let nav_font = resolved_px(&nav.font_size, 13.0);

            Ok(ChromeVisual {
                container_gap: resolved_px(&root.gap, 6.0),
                icon_size: px((nav_font.get() + 1.0).clamp(11.0, 18.0)),
                summary_fg: resolved_color(&summary.foreground, rgb(0x525b68)),
                summary_font_size: resolved_px(&summary.font_size, 12.5),
                opacity: resolved_opacity(&root.opacity, 1.0),
                animations_enabled: !state.reduced_motion,
            })
        };

        Ok(build().unwrap_or(ChromeVisual {
            container_gap: px(6.0),
            icon_size: px(14.0),
            summary_fg: rgb(0xd92d20),
            summary_font_size: px(12.5),
            opacity: 1.0,
            animations_enabled: true,
        }))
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
    ) -> Result<PartVisual> {
        let state = r.read(self.runtime.state_signal())?;
        let material_mode = resolve_material_mode(r, self.runtime, self.material_pref)?;
        let dynamic_style = read_dynamic_style(r, self.dynamic_patch)?;

        let build = || -> std::result::Result<PartVisual, StyleError> {
            let recipe = state.styles.recipe("pagination")?;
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

            Ok(PartVisual {
                width: match style.width {
                    Resolved::Value(w) => Length::from(w),
                    _ => Length::Auto,
                },
                min_width: match style.min_width {
                    Resolved::Value(w) => Length::from(w),
                    _ => Length::Auto,
                },
                height: match style.height {
                    Resolved::Value(h) => Length::from(h),
                    _ => Length::from(px(30.0)),
                },
                padding_left: resolved_px(&style.padding_left, 0.0),
                padding_right: resolved_px(&style.padding_right, 0.0),
                gap: resolved_px(&style.gap, 4.0),
                radius: resolved_px(&style.radius, 6.0).into(),
                border_width: resolved_px(&style.border_width, 1.0).into(),
                border_style: style.border_style.unwrap_or(BorderStyle::Solid),
                border_color: resolved_color(&style.border_color, transparent),
                bg: resolved_background(&style, transparent),
                fg: resolved_color(&style.foreground, rgb(0x3f4754)),
                font_size: resolved_px(&style.font_size, 13.0),
                font_weight: style.font_weight.unwrap_or(500),
                opacity: resolved_opacity(&style.opacity, 1.0),
                outline_style,
                outline_width,
                outline_offset,
                outline_color,
            })
        };

        Ok(build().unwrap_or_else(|_| PartVisual::error_fallback()))
    }
}

#[derive(Clone)]
enum TotalSource {
    Pages(Property<usize>),
    Items(Property<usize>),
}

/// Interactive page-navigation bar supporting windowed page slots, ellipsis jumps,
/// page-size switching, quick jump input, item-range summaries, and compact simple mode.
#[derive(Clone)]
pub struct Pagination {
    total_source: TotalSource,
    page: Option<PaginationBinding>,
    default_page: usize,
    on_page_change: Option<PageChangeCallback>,
    page_size: Option<PaginationBinding>,
    default_page_size: usize,
    page_size_options: Vec<usize>,
    on_page_size_change: Option<PageSizeChangeCallback>,
    sibling_count: usize,
    boundary_count: usize,
    show_edges: bool,
    simple: bool,
    show_quick_jumper: bool,
    show_total: bool,
    total_formatter: Option<TotalFormatter>,
    hide_on_single_page: bool,
    disabled: Property<bool>,
    accessible_label: Property<SharedString>,
    size: Option<ControlSize>,
    variant: Option<String>,
    icons: WidgetIcons,
    style: StylePatch,
    dynamic_style: Option<Signal<StylePatch>>,
    scopes: Vec<ThemeScope>,
    theme: Option<ThemeRuntime>,
    material: MaterialPreference,
}

impl Pagination {
    /// Creates a page-count pagination bar spanning `1..=total_pages.max(1)`.
    pub fn new(total_pages: impl Into<Property<usize>>) -> Self {
        Self {
            total_source: TotalSource::Pages(total_pages.into()),
            page: None,
            default_page: 1,
            on_page_change: None,
            page_size: None,
            default_page_size: 10,
            page_size_options: Vec::new(),
            on_page_size_change: None,
            sibling_count: 1,
            boundary_count: 1,
            show_edges: false,
            simple: false,
            show_quick_jumper: false,
            show_total: false,
            total_formatter: None,
            hide_on_single_page: false,
            disabled: Property::from(false),
            accessible_label: Property::from(SharedString::from("Pagination")),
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

    /// Creates an item-count pagination bar computing `total_pages = ceil(total_items / page_size)`
    /// (minimum `1` page) with a default page size of `10`.
    pub fn from_items(total_items: impl Into<Property<usize>>) -> Self {
        let mut this = Self::new(1);
        this.total_source = TotalSource::Items(total_items.into());
        this
    }

    /// Binds a two-way [`Signal<usize>`], controlled [`Property<usize>`], or static 1-based page.
    pub fn page(mut self, page: impl Into<PaginationBinding>) -> Self {
        self.page = Some(page.into());
        self
    }

    /// Sets the initial 1-based page used in uncontrolled mode (defaults to `1`).
    pub fn default_page(mut self, page: usize) -> Self {
        self.default_page = page.max(1);
        self
    }

    /// Registers a callback invoked with the target 1-based page when user interaction navigates.
    pub fn on_page_change(
        mut self,
        handler: impl Fn(usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_page_change = Some(Rc::new(handler));
        self
    }

    /// Binds the active page size (`>= 1`) to a [`Signal<usize>`], [`Property<usize>`], or constant.
    pub fn page_size(mut self, page_size: impl Into<PaginationBinding>) -> Self {
        self.page_size = Some(page_size.into());
        self
    }

    /// Sets the initial page size in uncontrolled mode (defaults to `10`).
    pub fn default_page_size(mut self, page_size: usize) -> Self {
        self.default_page_size = page_size.max(1);
        self
    }

    /// Enables a per-page selector with the provided positive page-size options (deduplicated).
    pub fn page_size_options(mut self, options: impl IntoIterator<Item = usize>) -> Self {
        let mut seen = HashSet::new();
        self.page_size_options = options
            .into_iter()
            .filter(|&n| n > 0 && seen.insert(n))
            .collect();
        self
    }

    /// Registers a callback invoked with `(clamped_page, new_page_size)` when page size changes.
    pub fn on_page_size_change(
        mut self,
        handler: impl Fn(usize, usize, &mut Context<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.on_page_size_change = Some(Rc::new(handler));
        self
    }

    /// Sets how many sibling pages appear on either side of the active page (defaults to `1`).
    pub fn sibling_count(mut self, count: usize) -> Self {
        self.sibling_count = count;
        self
    }

    /// Sets how many boundary pages remain pinned at the start and end (defaults to `1`).
    pub fn boundary_count(mut self, count: usize) -> Self {
        self.boundary_count = count;
        self
    }

    /// Shows or hides First/Last edge navigation buttons flanking Previous/Next.
    pub fn show_edges(mut self, show: bool) -> Self {
        self.show_edges = show;
        self
    }

    /// Enables compact `Prev [page] / total Next` mode.
    pub fn simple(mut self, simple: bool) -> Self {
        self.simple = simple;
        self
    }

    /// Shows a quick-jump numeric input alongside the standard page strip.
    pub fn show_quick_jumper(mut self, show: bool) -> Self {
        self.show_quick_jumper = show;
        self
    }

    /// Shows or hides the total item-range or page-count summary label.
    pub fn show_total(mut self, show: bool) -> Self {
        self.show_total = show;
        self
    }

    /// Customizes summary text formatting and implicitly enables [`Pagination::show_total`].
    pub fn total_formatter(
        mut self,
        formatter: impl Fn(PaginationSummary) -> SharedString + 'static,
    ) -> Self {
        self.total_formatter = Some(Rc::new(formatter));
        self.show_total = true;
        self
    }

    /// Collapses the pagination bar completely when `total_pages <= 1`.
    pub fn hide_on_single_page(mut self, hide: bool) -> Self {
        self.hide_on_single_page = hide;
        self
    }

    /// Disables all pagination buttons, selectors, and jump inputs.
    pub fn disabled(mut self, disabled: impl Into<Property<bool>>) -> Self {
        self.disabled = disabled.into();
        self
    }

    /// Overrides the root navigation landmark label (defaults to `"Pagination"`).
    pub fn accessible_label(mut self, label: impl Into<Property<SharedString>>) -> Self {
        self.accessible_label = label.into();
        self
    }

    /// Applies a [`ControlSize`] density layer (`Sm`, `Md`, or `Lg`).
    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Selects a named recipe variant (`"default"`, `"outlined"`, `"ghost"`, or `"pill"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides icons used by navigation chevrons and embedded controls.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Sets how this widget resolves theme surfaces and materials.
    pub fn material_mode(mut self, mode: MaterialMode) -> Self {
        self.material = MaterialPreference::Fixed(mode);
        self
    }

    /// Binds material resolution dynamically to a reactive signal (`None` follows theme default).
    pub fn material_mode_signal(mut self, mode: Signal<Option<MaterialMode>>) -> Self {
        self.material = MaterialPreference::Dynamic(mode);
        self
    }

    /// Appends a theme scope layer applied when resolving this component's recipe.
    pub fn scope(mut self, scope: impl Into<ThemeScope>) -> Self {
        self.scopes.push(scope.into());
        self
    }

    /// Overrides the theme runtime used by this component and its embedded controls.
    pub fn theme(mut self, runtime: ThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Binds a reactive [`StylePatch`] layered on top of static instance styling.
    pub fn dynamic_style(mut self, patch: Signal<StylePatch>) -> Self {
        self.dynamic_style = Some(patch);
        self
    }

    /// Validates the recipe, parts, variant, and instance patches against the active theme.
    pub fn validate(
        &self,
        context: &ResolveContext<'_>,
        styles: &crate::style::ComponentStyles,
    ) -> std::result::Result<(), StyleError> {
        validate_component_style(
            context,
            styles,
            "pagination",
            PAGINATION_PARTS,
            &self.scopes,
            &self.style,
            self.variant.as_deref(),
        )
    }
}

impl WidgetStyled for Pagination {
    type Part = PaginationPart;

    fn style_mut(&mut self) -> &mut StylePatch {
        &mut self.style
    }
}

fn render_nav_button(
    direction: NavDirection,
    cfg: PaginationConfig,
    chrome: Signal<ChromeVisual>,
    timing: Transition,
    resolved_icons: Rc<WidgetIcons>,
    button_disabled_sig: Signal<bool>,
    on_activate: impl Fn(&mut Context<'_>) -> Result<()> + 'static,
) -> AnyElement {
    component(move |cx| {
        let hovered = cx.signal(false);
        let pressed = cx.signal(false);
        let focus_visible = cx.signal(false);

        let visual = cx
            .derived({
                let cfg = cfg.clone();
                move |r| {
                    let disabled = *r.read(button_disabled_sig)?;
                    cfg.compute_part(
                        r,
                        "nav_button",
                        disabled,
                        *r.read(hovered)?,
                        *r.read(pressed)?,
                        *r.read(focus_visible)?,
                    )
                }
            })
            .expect("pagination nav button visual");

        let fg_sig = cx
            .derived(move |r| Ok(r.read(visual)?.fg))
            .expect("pagination nav button fg");

        let press = Pressable::new({
            move |cx| {
                if *cx.read(button_disabled_sig)? {
                    return Ok(());
                }
                on_activate(cx)
            }
        })
        .pressed_signal(pressed);

        let label: &'static str = match direction {
            NavDirection::First => "First page",
            NavDirection::Prev => "Previous page",
            NavDirection::Next => "Next page",
            NavDirection::Last => "Last page",
        };

        let icon_el: AnyElement = match direction {
            NavDirection::Prev => resolved_icons.resolve(BuiltinIcon::ChevronLeft).render(
                &IconContext {
                    size: Property::from_signal(chrome, |c| Length::from(c.icon_size)),
                    color: fg_sig,
                },
                cx,
            ),
            NavDirection::Next => resolved_icons.resolve(BuiltinIcon::ChevronRight).render(
                &IconContext {
                    size: Property::from_signal(chrome, |c| Length::from(c.icon_size)),
                    color: fg_sig,
                },
                cx,
            ),
            NavDirection::First | NavDirection::Last => {
                let builtin = if matches!(direction, NavDirection::First) {
                    BuiltinIcon::ChevronLeft
                } else {
                    BuiltinIcon::ChevronRight
                };
                let edge_icon = resolved_icons.resolve(builtin);
                let first_glyph = edge_icon.render(
                    &IconContext {
                        size: Property::from_signal(chrome, |c| {
                            Length::from(px((c.icon_size.get() * 0.78).round()))
                        }),
                        color: fg_sig,
                    },
                    cx,
                );
                let second_glyph = edge_icon.render(
                    &IconContext {
                        size: Property::from_signal(chrome, |c| {
                            Length::from(px((c.icon_size.get() * 0.78).round()))
                        }),
                        color: fg_sig,
                    },
                    cx,
                );
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .child(first_glyph)
                    .child(second_glyph)
                    .into_element()
            }
        };

        div()
            .flex()
            .flex_row()
            .flex_shrink(0.0)
            .items_center()
            .justify_center()
            .w(Property::from_signal(visual, |v| v.width))
            .min_w(Property::from_signal(visual, |v| v.min_width))
            .h(Property::from_signal(visual, |v| v.height))
            .rounded(Property::from_signal(visual, |v| v.radius))
            .border(Property::from_signal(visual, |v| v.border_width))
            .border_style(Property::from_signal(visual, |v| v.border_style))
            .border_color(Property::from_signal(visual, |v| v.border_color))
            .bg(Property::from_signal(visual, |v| {
                Background::Fixed(v.bg.clone())
            }))
            .opacity(Property::from_signal(visual, |v| v.opacity))
            .outline_style(Property::from_signal(visual, |v| v.outline_style))
            .outline_width(Property::from_signal(visual, |v| v.outline_width))
            .outline_offset(Property::from_signal(visual, |v| v.outline_offset))
            .outline_color(Property::from_signal(visual, |v| v.outline_color))
            .transition(
                [
                    TransitionProperty::Opacity,
                    TransitionProperty::OutlineColor,
                ],
                timing,
            )
            .cursor(Property::from_signal(button_disabled_sig, |&d| {
                if d {
                    Cursor::NotAllowed
                } else {
                    Cursor::Pointer
                }
            }))
            .role(Role::Button)
            .label(label)
            .disabled(button_disabled_sig)
            .tab_stop(Property::from_signal(button_disabled_sig, |&d| !d))
            .on_hover(move |entered, cx| cx.set(hovered, entered))
            .on_focus_visible(move |visible, cx| cx.set(focus_visible, visible))
            .pressable(press)
            .child(icon_el)
    })
    .into_element()
}

impl Render for Pagination {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let runtime = resolve_runtime(cx, self.theme);
        let ancestor_scopes = resolve_scope_stack(cx).unwrap_or_else(|| Rc::from([]));
        let cfg = PaginationConfig {
            runtime,
            ancestor_scopes,
            instance_scopes: self.scopes.clone(),
            variant: self.variant.clone(),
            size_layer: self.size.and_then(pagination_size_patch),
            instance_patch: self.style.clone(),
            validation_cache: PatchValidationCache::default(),
            dynamic_patch: self.dynamic_style,
            material_pref: self.material,
        };

        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));
        let disabled_prop = self.disabled.clone();
        let is_disabled = cx
            .derived(move |r| Ok(r.read_prop(&disabled_prop)?))
            .expect("pagination disabled");

        let chrome = cx
            .derived({
                let cfg = cfg.clone();
                move |r| cfg.compute_chrome(r, *r.read(is_disabled)?)
            })
            .expect("pagination chrome visual");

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

        let internal_page = cx.signal(self.default_page.max(1));
        let page_binding = self.page.clone();

        let internal_page_size = cx.signal(self.default_page_size.max(1));
        let page_size_binding = self.page_size.clone();

        let total_source = self.total_source.clone();

        let read_page_size_now = {
            let page_size_binding = page_size_binding.clone();
            move |r: &dyn ReadAccess| -> Result<usize> {
                let raw = match &page_size_binding {
                    Some(PaginationBinding::Signal(sig)) => r.get_usize(*sig)?,
                    Some(PaginationBinding::ReadOnly(prop)) => r.get_usize_prop(prop)?,
                    None => r.get_usize(internal_page_size)?,
                };
                Ok(raw.max(1))
            }
        };

        let read_total_items_now = {
            let total_source = total_source.clone();
            move |r: &dyn ReadAccess| -> Result<Option<usize>> {
                match &total_source {
                    TotalSource::Pages(_) => Ok(None),
                    TotalSource::Items(prop) => Ok(Some(r.get_usize_prop(prop)?)),
                }
            }
        };

        let read_total_pages_with_size = {
            let total_source = total_source.clone();
            move |r: &dyn ReadAccess, page_size: usize| -> Result<usize> {
                match &total_source {
                    TotalSource::Pages(prop) => Ok(r.get_usize_prop(prop)?.max(1)),
                    TotalSource::Items(prop) => {
                        let items = r.get_usize_prop(prop)?;
                        Ok(items.div_ceil(page_size.max(1)).max(1))
                    }
                }
            }
        };

        let read_total_pages_now = {
            let read_page_size_now = read_page_size_now.clone();
            let read_total_pages_with_size = read_total_pages_with_size.clone();
            move |r: &dyn ReadAccess| -> Result<usize> {
                let page_size = read_page_size_now(r)?;
                read_total_pages_with_size(r, page_size)
            }
        };

        let read_raw_page_now = {
            let page_binding = page_binding.clone();
            move |r: &dyn ReadAccess| -> Result<usize> {
                let raw = match &page_binding {
                    Some(PaginationBinding::Signal(sig)) => r.get_usize(*sig)?,
                    Some(PaginationBinding::ReadOnly(prop)) => r.get_usize_prop(prop)?,
                    None => r.get_usize(internal_page)?,
                };
                Ok(raw.max(1))
            }
        };

        let read_clamped_page_now = {
            let read_raw_page_now = read_raw_page_now.clone();
            let read_total_pages_now = read_total_pages_now.clone();
            move |r: &dyn ReadAccess| -> Result<usize> {
                let total = read_total_pages_now(r)?;
                Ok(read_raw_page_now(r)?.clamp(1, total))
            }
        };

        let total_pages_sig = cx
            .derived({
                let read_total_pages_now = read_total_pages_now.clone();
                move |r| read_total_pages_now(r)
            })
            .expect("pagination total pages");

        let page_size_sig = cx
            .derived({
                let read_page_size_now = read_page_size_now.clone();
                move |r| read_page_size_now(r)
            })
            .expect("pagination page size");

        let active_page_sig = cx
            .derived({
                let read_clamped_page_now = read_clamped_page_now.clone();
                move |r| read_clamped_page_now(r)
            })
            .expect("pagination active page");

        let on_page_change = self.on_page_change.clone();
        let on_page_size_change = self.on_page_size_change.clone();

        let apply_page = Rc::new({
            let page_binding = page_binding.clone();
            let read_clamped_page_now = read_clamped_page_now.clone();
            let read_total_pages_now = read_total_pages_now.clone();
            let on_page_change = on_page_change.clone();
            move |target: usize, cx: &mut Context<'_>| -> Result<()> {
                let current = read_clamped_page_now(cx)?;
                let total = read_total_pages_now(cx)?;
                let next = target.clamp(1, total);
                if next == current {
                    return Ok(());
                }
                match &page_binding {
                    Some(PaginationBinding::Signal(sig)) => cx.set(*sig, next)?,
                    Some(PaginationBinding::ReadOnly(_)) => {}
                    None => cx.set(internal_page, next)?,
                }
                if let Some(cb) = &on_page_change {
                    cb(next, cx)?;
                }
                Ok(())
            }
        });

        let apply_page_size = Rc::new({
            let page_binding = page_binding.clone();
            let page_size_binding = page_size_binding.clone();
            let read_page_size_now = read_page_size_now.clone();
            let read_clamped_page_now = read_clamped_page_now.clone();
            let read_total_pages_with_size = read_total_pages_with_size.clone();
            let on_page_change = on_page_change.clone();
            let on_page_size_change = on_page_size_change.clone();
            move |new_size: usize, cx: &mut Context<'_>| -> Result<()> {
                let new_size = new_size.max(1);
                let old_size = read_page_size_now(cx)?;
                if new_size == old_size {
                    return Ok(());
                }
                let old_page = read_clamped_page_now(cx)?;
                let new_total = read_total_pages_with_size(cx, new_size)?;
                let next_page = old_page.clamp(1, new_total);

                match &page_size_binding {
                    Some(PaginationBinding::Signal(sig)) => cx.set(*sig, new_size)?,
                    Some(PaginationBinding::ReadOnly(_)) => {}
                    None => cx.set(internal_page_size, new_size)?,
                }

                if next_page != old_page {
                    match &page_binding {
                        Some(PaginationBinding::Signal(sig)) => cx.set(*sig, next_page)?,
                        Some(PaginationBinding::ReadOnly(_)) => {}
                        None => cx.set(internal_page, next_page)?,
                    }
                    if let Some(cb) = &on_page_change {
                        cb(next_page, cx)?;
                    }
                }
                if let Some(cb) = &on_page_size_change {
                    cb(next_page, new_size, cx)?;
                }
                Ok(())
            }
        });

        let hide_on_single_page = self.hide_on_single_page;
        let visible_keys = cx
            .derived(move |r| {
                let total = *r.read(total_pages_sig)?;
                if hide_on_single_page && total <= 1 {
                    Ok(Vec::<()>::new())
                } else {
                    Ok(vec![()])
                }
            })
            .expect("pagination visibility keys");

        let at_start_disabled = cx
            .derived(move |r| Ok(*r.read(is_disabled)? || *r.read(active_page_sig)? <= 1))
            .expect("pagination start nav disabled");
        let at_end_disabled = cx
            .derived(move |r| {
                Ok(*r.read(is_disabled)?
                    || *r.read(active_page_sig)? >= *r.read(total_pages_sig)?)
            })
            .expect("pagination end nav disabled");

        let sibling_count = self.sibling_count;
        let boundary_count = self.boundary_count;
        let show_edges = self.show_edges;
        let simple = self.simple;
        let show_quick_jumper = self.show_quick_jumper;
        let show_total = self.show_total;
        let total_formatter = self.total_formatter.clone();
        let page_size_options = self.page_size_options.clone();
        let effective_size = self.size.unwrap_or(ControlSize::Md);
        let control_h = control_height_for_size(effective_size);
        let instance_scopes = self.scopes.clone();
        let material = self.material;
        let accessible_label = self.accessible_label.clone();

        div()
            .flex()
            .flex_row()
            .items_center()
            .role(Role::Region)
            .label(accessible_label)
            .keyed_children(visible_keys, move |()| {
                let cfg = cfg.clone();
                let resolved_icons = Rc::clone(&resolved_icons);
                let apply_page = Rc::clone(&apply_page);
                let apply_page_size = Rc::clone(&apply_page_size);
                let read_clamped_page_now = read_clamped_page_now.clone();
                let read_total_pages_now = read_total_pages_now.clone();
                let read_total_items_now = read_total_items_now.clone();
                let total_formatter = total_formatter.clone();
                let page_size_options = page_size_options.clone();
                let instance_scopes = instance_scopes.clone();

                component(move |cx| {
                    let mut row = div()
                        .flex()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap(Property::from_signal(chrome, |c| {
                            AbsoluteLength::from(c.container_gap)
                        }))
                        .opacity(Property::from_signal(chrome, |c| c.opacity));

                    if show_total {
                        let total_formatter = total_formatter.clone();
                        let read_total_items_now = read_total_items_now.clone();
                        let summary_text = cx
                            .derived(move |r| {
                                let page = *r.read(active_page_sig)?;
                                let page_size = *r.read(page_size_sig)?;
                                let total_pages = *r.read(total_pages_sig)?;
                                let maybe_items = read_total_items_now(r)?;
                                let summary = compute_summary(
                                    page,
                                    page_size,
                                    maybe_items.unwrap_or(0),
                                    total_pages,
                                );
                                if let Some(fmt) = &total_formatter {
                                    Ok(fmt(summary))
                                } else if let Some(total_items) = maybe_items {
                                    if total_items == 0 {
                                        Ok(SharedString::from("0 items"))
                                    } else {
                                        Ok(SharedString::from(format!(
                                            "{}-{} of {} items",
                                            summary.start_item,
                                            summary.end_item,
                                            summary.total_items
                                        )))
                                    }
                                } else {
                                    Ok(SharedString::from(format!(
                                        "Page {} of {}",
                                        summary.page, summary.total_pages
                                    )))
                                }
                            })
                            .expect("pagination summary text");

                        row = row.child(
                            div().flex().flex_row().items_center().mr(px(2.0)).child(
                                text(Property::from_signal(summary_text, Clone::clone))
                                    .whitespace_nowrap()
                                    .text_color(Property::from_signal(chrome, |c| c.summary_fg))
                                    .text_size(Property::from_signal(chrome, |c| {
                                        AbsoluteLength::from(c.summary_font_size)
                                    })),
                            ),
                        );
                    }

                    if show_edges {
                        let apply_page = Rc::clone(&apply_page);
                        row = row.child(render_nav_button(
                            NavDirection::First,
                            cfg.clone(),
                            chrome,
                            timing,
                            Rc::clone(&resolved_icons),
                            at_start_disabled,
                            move |cx| apply_page(1, cx),
                        ));
                    }

                    {
                        let apply_page = Rc::clone(&apply_page);
                        let read_clamped_page_now = read_clamped_page_now.clone();
                        row = row.child(render_nav_button(
                            NavDirection::Prev,
                            cfg.clone(),
                            chrome,
                            timing,
                            Rc::clone(&resolved_icons),
                            at_start_disabled,
                            move |cx| {
                                let current = read_clamped_page_now(cx)?;
                                apply_page(current.saturating_sub(1).max(1), cx)
                            },
                        ));
                    }

                    if simple {
                        let apply_page = Rc::clone(&apply_page);
                        let read_total_pages_now = read_total_pages_now.clone();
                        let mut input = NumberInput::new()
                            .value(Property::from_signal(active_page_sig, |&p| p as f64))
                            .min(1.0)
                            .precision(0)
                            .stepper(NumberStepperStyle::Hidden)
                            .size(effective_size)
                            .disabled(Property::from_signal(is_disabled, |&d| d))
                            .accessible_label("Current page")
                            .icons((*resolved_icons).clone())
                            .theme(runtime)
                            .min_w(px(44.0))
                            .w(px(52.0))
                            .h(control_h)
                            .on_commit(move |val, cx| {
                                let total = read_total_pages_now(cx)?;
                                let target = if val.is_finite() {
                                    (val.round() as isize).clamp(1, total as isize) as usize
                                } else {
                                    1
                                };
                                apply_page(target, cx)
                            });
                        for scope in &instance_scopes {
                            input = input.scope(scope.clone());
                        }
                        match material {
                            MaterialPreference::Follow => {}
                            MaterialPreference::Fixed(mode) => input = input.material_mode(mode),
                            MaterialPreference::Dynamic(sig) => {
                                input = input.material_mode_signal(sig)
                            }
                        }

                        let total_label = cx
                            .derived(move |r| {
                                Ok(SharedString::from(format!(
                                    "/ {}",
                                    *r.read(total_pages_sig)?
                                )))
                            })
                            .expect("pagination simple total");

                        row = row.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .child(input)
                                .child(
                                    text(Property::from_signal(total_label, Clone::clone))
                                        .whitespace_nowrap()
                                        .text_color(Property::from_signal(chrome, |c| c.summary_fg))
                                        .text_size(Property::from_signal(chrome, |c| {
                                            AbsoluteLength::from(c.summary_font_size)
                                        })),
                                ),
                        );
                    } else {
                        let slots_sig = cx
                            .derived(move |r| {
                                let current = *r.read(active_page_sig)?;
                                let total = *r.read(total_pages_sig)?;
                                Ok(compute_pagination_slots(
                                    current,
                                    total,
                                    sibling_count,
                                    boundary_count,
                                ))
                            })
                            .expect("pagination slots");

                        let items_container = div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(Property::from_signal(chrome, |c| {
                                AbsoluteLength::from(c.container_gap)
                            }))
                            .keyed_children(slots_sig, {
                                let cfg = cfg.clone();
                                let apply_page = Rc::clone(&apply_page);
                                let read_clamped_page_now = read_clamped_page_now.clone();
                                move |slot| {
                                    let cfg = cfg.clone();
                                    let apply_page = Rc::clone(&apply_page);
                                    let read_clamped_page_now = read_clamped_page_now.clone();

                                    component(move |cx| {
                                        let hovered = cx.signal(false);
                                        let pressed = cx.signal(false);
                                        let focus_visible = cx.signal(false);

                                        match slot {
                                            PaginationSlot::Page(page_num) => {
                                                let is_active = cx
                                                    .derived(move |r| {
                                                        Ok(*r.read(active_page_sig)? == page_num)
                                                    })
                                                    .expect("pagination page active");
                                                let visual = cx
                                                    .derived({
                                                        let cfg = cfg.clone();
                                                        move |r| {
                                                            let disabled = *r.read(is_disabled)?;
                                                            let active = *r.read(is_active)?;
                                                            let part = if active {
                                                                "active_item"
                                                            } else {
                                                                "item"
                                                            };
                                                            cfg.compute_part(
                                                                r,
                                                                part,
                                                                disabled,
                                                                *r.read(hovered)?,
                                                                *r.read(pressed)?,
                                                                *r.read(focus_visible)?,
                                                            )
                                                        }
                                                    })
                                                    .expect("pagination page visual");

                                                let press = Pressable::new({
                                                    let apply_page = Rc::clone(&apply_page);
                                                    move |cx| {
                                                        if *cx.read(is_disabled)? {
                                                            return Ok(());
                                                        }
                                                        apply_page(page_num, cx)
                                                    }
                                                })
                                                .pressed_signal(pressed);

                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_shrink(0.0)
                                                    .items_center()
                                                    .justify_center()
                                                    .min_w(Property::from_signal(visual, |v| {
                                                        v.min_width
                                                    }))
                                                    .h(Property::from_signal(visual, |v| v.height))
                                                    .pl(Property::from_signal(visual, |v| {
                                                        AbsoluteLength::from(v.padding_left)
                                                    }))
                                                    .pr(Property::from_signal(visual, |v| {
                                                        AbsoluteLength::from(v.padding_right)
                                                    }))
                                                    .rounded(Property::from_signal(visual, |v| {
                                                        v.radius
                                                    }))
                                                    .border(Property::from_signal(visual, |v| {
                                                        v.border_width
                                                    }))
                                                    .border_style(Property::from_signal(
                                                        visual,
                                                        |v| v.border_style,
                                                    ))
                                                    .border_color(Property::from_signal(
                                                        visual,
                                                        |v| v.border_color,
                                                    ))
                                                    .bg(Property::from_signal(visual, |v| {
                                                        Background::Fixed(v.bg.clone())
                                                    }))
                                                    .opacity(Property::from_signal(visual, |v| {
                                                        v.opacity
                                                    }))
                                                    .outline_style(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_style,
                                                    ))
                                                    .outline_width(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_width,
                                                    ))
                                                    .outline_offset(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_offset,
                                                    ))
                                                    .outline_color(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_color,
                                                    ))
                                                    .cursor(Property::from_signal(
                                                        is_disabled,
                                                        |&d| {
                                                            if d {
                                                                Cursor::NotAllowed
                                                            } else {
                                                                Cursor::Pointer
                                                            }
                                                        },
                                                    ))
                                                    .role(Role::Button)
                                                    .label(format!("Page {page_num}"))
                                                    .selected(Property::from_signal(
                                                        is_active,
                                                        |&a| a,
                                                    ))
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
                                                        text(page_num.to_string())
                                                            .whitespace_nowrap()
                                                            .text_color(Property::from_signal(
                                                                visual,
                                                                |v| v.fg,
                                                            ))
                                                            .text_size(Property::from_signal(
                                                                visual,
                                                                |v| {
                                                                    AbsoluteLength::from(
                                                                        v.font_size,
                                                                    )
                                                                },
                                                            ))
                                                            .font_weight(Property::from_signal(
                                                                visual,
                                                                |v| v.font_weight,
                                                            )),
                                                    )
                                            }
                                            PaginationSlot::EllipsisPrev
                                            | PaginationSlot::EllipsisNext => {
                                                let is_prev =
                                                    matches!(slot, PaginationSlot::EllipsisPrev);
                                                let step = ellipsis_jump_step(sibling_count);
                                                let visual = cx
                                                    .derived({
                                                        let cfg = cfg.clone();
                                                        move |r| {
                                                            let disabled = *r.read(is_disabled)?;
                                                            cfg.compute_part(
                                                                r,
                                                                "ellipsis",
                                                                disabled,
                                                                *r.read(hovered)?,
                                                                *r.read(pressed)?,
                                                                *r.read(focus_visible)?,
                                                            )
                                                        }
                                                    })
                                                    .expect("pagination ellipsis visual");

                                                let glyph = cx
                                                    .derived(move |r| {
                                                        if *r.read(hovered)?
                                                            && !*r.read(is_disabled)?
                                                        {
                                                            Ok(SharedString::from(if is_prev {
                                                                "«"
                                                            } else {
                                                                "»"
                                                            }))
                                                        } else {
                                                            Ok(SharedString::from("•••"))
                                                        }
                                                    })
                                                    .expect("pagination ellipsis glyph");

                                                let press = Pressable::new({
                                                    let apply_page = Rc::clone(&apply_page);
                                                    let read_clamped_page_now =
                                                        read_clamped_page_now.clone();
                                                    move |cx| {
                                                        if *cx.read(is_disabled)? {
                                                            return Ok(());
                                                        }
                                                        let cur = read_clamped_page_now(cx)?;
                                                        let target = if is_prev {
                                                            cur.saturating_sub(step).max(1)
                                                        } else {
                                                            cur.saturating_add(step)
                                                        };
                                                        apply_page(target, cx)
                                                    }
                                                })
                                                .pressed_signal(pressed);

                                                let jump_label = if is_prev {
                                                    format!("Jump backward {step} pages")
                                                } else {
                                                    format!("Jump forward {step} pages")
                                                };

                                                div()
                                                    .flex()
                                                    .flex_row()
                                                    .flex_shrink(0.0)
                                                    .items_center()
                                                    .justify_center()
                                                    .min_w(Property::from_signal(visual, |v| {
                                                        v.min_width
                                                    }))
                                                    .h(Property::from_signal(visual, |v| v.height))
                                                    .pl(Property::from_signal(visual, |v| {
                                                        AbsoluteLength::from(v.padding_left)
                                                    }))
                                                    .pr(Property::from_signal(visual, |v| {
                                                        AbsoluteLength::from(v.padding_right)
                                                    }))
                                                    .rounded(Property::from_signal(visual, |v| {
                                                        v.radius
                                                    }))
                                                    .bg(Property::from_signal(visual, |v| {
                                                        Background::Fixed(v.bg.clone())
                                                    }))
                                                    .opacity(Property::from_signal(visual, |v| {
                                                        v.opacity
                                                    }))
                                                    .outline_style(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_style,
                                                    ))
                                                    .outline_width(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_width,
                                                    ))
                                                    .outline_offset(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_offset,
                                                    ))
                                                    .outline_color(Property::from_signal(
                                                        visual,
                                                        |v| v.outline_color,
                                                    ))
                                                    .transition(
                                                        [
                                                            TransitionProperty::Opacity,
                                                            TransitionProperty::OutlineColor,
                                                        ],
                                                        timing,
                                                    )
                                                    .cursor(Property::from_signal(
                                                        is_disabled,
                                                        |&d| {
                                                            if d {
                                                                Cursor::NotAllowed
                                                            } else {
                                                                Cursor::Pointer
                                                            }
                                                        },
                                                    ))
                                                    .role(Role::Button)
                                                    .label(jump_label)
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
                                                        text(Property::from_signal(
                                                            glyph,
                                                            Clone::clone,
                                                        ))
                                                        .whitespace_nowrap()
                                                        .text_color(Property::from_signal(
                                                            visual,
                                                            |v| v.fg,
                                                        ))
                                                        .text_size(Property::from_signal(
                                                            visual,
                                                            |v| AbsoluteLength::from(v.font_size),
                                                        ))
                                                        .font_weight(Property::from_signal(
                                                            visual,
                                                            |v| v.font_weight,
                                                        )),
                                                    )
                                            }
                                        }
                                    })
                                }
                            });
                        row = row.child(items_container);
                    }

                    {
                        let apply_page = Rc::clone(&apply_page);
                        let read_clamped_page_now = read_clamped_page_now.clone();
                        let read_total_pages_now = read_total_pages_now.clone();
                        row = row.child(render_nav_button(
                            NavDirection::Next,
                            cfg.clone(),
                            chrome,
                            timing,
                            Rc::clone(&resolved_icons),
                            at_end_disabled,
                            move |cx| {
                                let current = read_clamped_page_now(cx)?;
                                let total = read_total_pages_now(cx)?;
                                apply_page(current.saturating_add(1).min(total), cx)
                            },
                        ));
                    }

                    if show_edges {
                        let apply_page = Rc::clone(&apply_page);
                        let read_total_pages_now = read_total_pages_now.clone();
                        row = row.child(render_nav_button(
                            NavDirection::Last,
                            cfg.clone(),
                            chrome,
                            timing,
                            Rc::clone(&resolved_icons),
                            at_end_disabled,
                            move |cx| {
                                let total = read_total_pages_now(cx)?;
                                apply_page(total, cx)
                            },
                        ));
                    }

                    if !simple && !page_size_options.is_empty() {
                        let options: Vec<SelectOption> = page_size_options
                            .iter()
                            .map(|&n| SelectOption::new(n.to_string(), format!("{n} / page")))
                            .collect();
                        let selected_label_sig = cx
                            .derived(move |r| {
                                Ok(SharedString::from(r.read(page_size_sig)?.to_string()))
                            })
                            .expect("pagination page size value");
                        let apply_page_size = Rc::clone(&apply_page_size);

                        let mut select = Select::new(
                            Property::from_signal(selected_label_sig, Clone::clone),
                            options,
                        )
                        .size(effective_size)
                        .disabled(Property::from_signal(is_disabled, |&d| d))
                        .aria_label("Items per page")
                        .icons((*resolved_icons).clone())
                        .theme(runtime)
                        .min_w(px(92.0))
                        .w(px(108.0))
                        .h(control_h)
                        .on_change(move |value, cx| {
                            if let Ok(parsed) = value.as_str().trim().parse::<usize>()
                                && parsed > 0
                            {
                                apply_page_size(parsed, cx)?;
                            }
                            Ok(())
                        });
                        for scope in &instance_scopes {
                            select = select.scope(scope.clone());
                        }
                        match material {
                            MaterialPreference::Follow => {}
                            MaterialPreference::Fixed(mode) => select = select.material_mode(mode),
                            MaterialPreference::Dynamic(sig) => {
                                select = select.material_mode_signal(sig)
                            }
                        }
                        row = row.child(select);
                    }

                    if !simple && show_quick_jumper {
                        let apply_page = Rc::clone(&apply_page);
                        let read_total_pages_now = read_total_pages_now.clone();
                        let mut jumper = NumberInput::new()
                            .value(Property::from_signal(active_page_sig, |&p| p as f64))
                            .min(1.0)
                            .precision(0)
                            .stepper(NumberStepperStyle::Hidden)
                            .size(effective_size)
                            .disabled(Property::from_signal(is_disabled, |&d| d))
                            .accessible_label("Jump to page")
                            .icons((*resolved_icons).clone())
                            .theme(runtime)
                            .min_w(px(46.0))
                            .w(px(54.0))
                            .h(control_h)
                            .on_commit(move |val, cx| {
                                let total = read_total_pages_now(cx)?;
                                let target = if val.is_finite() {
                                    (val.round() as isize).clamp(1, total as isize) as usize
                                } else {
                                    1
                                };
                                apply_page(target, cx)
                            });
                        for scope in &instance_scopes {
                            jumper = jumper.scope(scope.clone());
                        }
                        match material {
                            MaterialPreference::Follow => {}
                            MaterialPreference::Fixed(mode) => jumper = jumper.material_mode(mode),
                            MaterialPreference::Dynamic(sig) => {
                                jumper = jumper.material_mode_signal(sig)
                            }
                        }

                        row = row.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .ml(px(2.0))
                                .child(
                                    text("Go to")
                                        .whitespace_nowrap()
                                        .text_color(Property::from_signal(chrome, |c| c.summary_fg))
                                        .text_size(Property::from_signal(chrome, |c| {
                                            AbsoluteLength::from(c.summary_font_size)
                                        })),
                                )
                                .child(jumper),
                        );
                    }

                    row
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{PaginationSlot, compute_pagination_slots, compute_summary, ellipsis_jump_step};

    #[test]
    fn small_total_renders_all_pages_without_ellipsis() {
        let slots = compute_pagination_slots(3, 7, 1, 1);
        assert_eq!(
            slots,
            vec![
                PaginationSlot::Page(1),
                PaginationSlot::Page(2),
                PaginationSlot::Page(3),
                PaginationSlot::Page(4),
                PaginationSlot::Page(5),
                PaginationSlot::Page(6),
                PaginationSlot::Page(7),
            ]
        );
    }

    #[test]
    fn large_total_shifts_windows_around_start_middle_and_end() {
        assert_eq!(
            compute_pagination_slots(1, 20, 1, 1),
            vec![
                PaginationSlot::Page(1),
                PaginationSlot::Page(2),
                PaginationSlot::Page(3),
                PaginationSlot::Page(4),
                PaginationSlot::Page(5),
                PaginationSlot::EllipsisNext,
                PaginationSlot::Page(20),
            ]
        );

        assert_eq!(
            compute_pagination_slots(10, 20, 1, 1),
            vec![
                PaginationSlot::Page(1),
                PaginationSlot::EllipsisPrev,
                PaginationSlot::Page(9),
                PaginationSlot::Page(10),
                PaginationSlot::Page(11),
                PaginationSlot::EllipsisNext,
                PaginationSlot::Page(20),
            ]
        );

        assert_eq!(
            compute_pagination_slots(19, 20, 1, 1),
            vec![
                PaginationSlot::Page(1),
                PaginationSlot::EllipsisPrev,
                PaginationSlot::Page(16),
                PaginationSlot::Page(17),
                PaginationSlot::Page(18),
                PaginationSlot::Page(19),
                PaginationSlot::Page(20),
            ]
        );
    }

    #[test]
    fn zero_total_and_zero_boundary_handle_edges_cleanly() {
        assert_eq!(
            compute_pagination_slots(1, 0, 1, 1),
            vec![PaginationSlot::Page(1)]
        );
        assert_eq!(
            compute_pagination_slots(5, 10, 1, 0),
            vec![
                PaginationSlot::EllipsisPrev,
                PaginationSlot::Page(4),
                PaginationSlot::Page(5),
                PaginationSlot::Page(6),
                PaginationSlot::EllipsisNext,
            ]
        );
        assert_eq!(ellipsis_jump_step(1), 5);
        assert_eq!(ellipsis_jump_step(2), 7);
    }

    #[test]
    fn compute_summary_clamps_ranges_and_handles_empty_items() {
        let empty = compute_summary(3, 10, 0, 1);
        assert_eq!(empty.page, 1);
        assert_eq!(empty.start_item, 0);
        assert_eq!(empty.end_item, 0);

        let partial = compute_summary(99, 10, 95, 10);
        assert_eq!(partial.page, 10);
        assert_eq!(partial.total_pages, 10);
        assert_eq!(partial.start_item, 91);
        assert_eq!(partial.end_item, 95);
    }
}
