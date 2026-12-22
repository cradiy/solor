//! Hierarchical navigation [`Breadcrumb`] trail with custom separators, reactive items,
//! and automatic middle-segment overflow collapsing into a [`DropdownMenu`].
use std::{ops::Range, rc::Rc, time::Duration};

use anyhow::Result;
use solor::{
    AbsoluteLength, AnyElement, Context, Div, IntoElement, Length, ReadContext, Render,
    SharedString, Signal, StyleRefinement, Styled, Transition, TransitionProperty, component, div,
    px,
    semantics::Role,
    style::{Background, Cursor, Property},
    text,
};

use super::{DropdownMenu, MenuItem};
use crate::{
    Interactive, Pressable,
    appearance::{
        BreadcrumbItemState, BreadcrumbItemStyle, BreadcrumbSpec, BreadcrumbStyle, UnstyledTheme,
        WidgetTheme, WidgetThemeRuntime, resolve_widget_theme,
    },
    icon::{BuiltinIcon, IconContext, IconSource, WidgetIcons, resolve_icons},
    style::ControlSize,
};

type NavigateCallback = Rc<dyn Fn(SharedString, &mut Context<'_>) -> Result<()>>;
type BreadcrumbStyleHook = Rc<dyn Fn(&mut BreadcrumbStyle, &ReadContext<'_>) -> Result<()>>;
type BreadcrumbItemStyleHook =
    Rc<dyn Fn(&mut BreadcrumbItemStyle, BreadcrumbItemState, &ReadContext<'_>) -> Result<()>>;
type BreadcrumbDecorator = Box<dyn FnOnce(Div, &mut Context<'_>) -> Result<AnyElement>>;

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
    pub label: Property<SharedString>,
    /// Optional leading icon.
    pub icon: Option<IconSource>,
    /// Disables navigation for this specific crumb.
    pub disabled: bool,
    /// Marks this crumb as the non-interactive active destination.
    pub current: bool,
}

impl BreadcrumbItem {
    /// Creates a breadcrumb item with `id` and display `label`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<Property<SharedString>>) -> Self {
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

#[derive(Clone)]
struct BreadcrumbStyleResolver {
    runtime: Option<WidgetThemeRuntime>,
    variant: Option<String>,
    size: ControlSize,
    style_hook: Option<BreadcrumbStyleHook>,
    item_style_hook: Option<BreadcrumbItemStyleHook>,
}

impl BreadcrumbStyleResolver {
    fn resolve_chrome(&self, r: &ReadContext<'_>) -> Result<BreadcrumbStyle> {
        let spec = BreadcrumbSpec {
            variant: self.variant.as_deref(),
            size: self.size,
        };
        let mut style = match self.runtime {
            Some(rt) => r.read(rt.state_signal())?.theme.breadcrumb_style(spec),
            None => UnstyledTheme.breadcrumb_style(spec),
        };
        if let Some(hook) = &self.style_hook {
            hook(&mut style, r)?;
        }
        Ok(style)
    }

    fn resolve_item(
        &self,
        r: &ReadContext<'_>,
        state: BreadcrumbItemState,
    ) -> Result<BreadcrumbItemStyle> {
        let spec = BreadcrumbSpec {
            variant: self.variant.as_deref(),
            size: self.size,
        };
        let mut style = match self.runtime {
            Some(rt) => r
                .read(rt.state_signal())?
                .theme
                .breadcrumb_item_style(spec, state),
            None => UnstyledTheme.breadcrumb_item_style(spec, state),
        };
        if let Some(hook) = &self.item_style_hook {
            hook(&mut style, state, r)?;
        }
        Ok(style)
    }
}

fn render_separator(
    sep: &BreadcrumbSeparator,
    chrome: Signal<BreadcrumbStyle>,
    icons: &WidgetIcons,
    cx: &mut Context<'_>,
) -> AnyElement {
    let sep_fg = cx
        .derived(move |r| Ok(r.read(chrome)?.separator_fg))
        .expect("breadcrumb sep fg");
    match sep {
        BreadcrumbSeparator::Chevron => icons.resolve(BuiltinIcon::ChevronRight).render(
            &IconContext {
                size: Property::from_signal(chrome, |c| Length::from(c.separator_size)),
                color: sep_fg,
            },
            cx,
        ),
        BreadcrumbSeparator::Icon(source) => source.render(
            &IconContext {
                size: Property::from_signal(chrome, |c| Length::from(c.separator_size)),
                color: sep_fg,
            },
            cx,
        ),
        BreadcrumbSeparator::Slash => text("/")
            .whitespace_nowrap()
            .text_size(Property::from_signal(chrome, |c| {
                AbsoluteLength::from(c.separator_size)
            }))
            .text_color(Property::from_signal(chrome, |c| c.separator_fg))
            .into_element(),
        BreadcrumbSeparator::Text(label) => text(label.clone())
            .whitespace_nowrap()
            .text_size(Property::from_signal(chrome, |c| {
                AbsoluteLength::from(c.separator_size)
            }))
            .text_color(Property::from_signal(chrome, |c| c.separator_fg))
            .into_element(),
    }
}

/// Hierarchical path navigation trail supporting dynamic items and automatic middle collapsing.
pub struct Breadcrumb {
    items: BreadcrumbItems,
    separator: BreadcrumbSeparator,
    max_items: Option<usize>,
    items_before_collapse: usize,
    items_after_collapse: Option<usize>,
    on_navigate: Option<NavigateCallback>,
    accessible_label: Property<SharedString>,
    disabled: Property<bool>,
    size: ControlSize,
    variant: Option<String>,
    icons: WidgetIcons,
    theme: Option<WidgetThemeRuntime>,
    user_style: StyleRefinement,
    style_hook: Option<BreadcrumbStyleHook>,
    item_style_hook: Option<BreadcrumbItemStyleHook>,
    decorator: Option<BreadcrumbDecorator>,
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
            size: ControlSize::Md,
            variant: None,
            icons: WidgetIcons::default(),
            theme: None,
            user_style: StyleRefinement::default(),
            style_hook: None,
            item_style_hook: None,
            decorator: None,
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
        self.size = size;
        self
    }

    /// Selects a named variant (`"default"` or `"subtle"`).
    pub fn variant(mut self, variant: impl Into<String>) -> Self {
        self.variant = Some(variant.into());
        self
    }

    /// Overrides the [`WidgetIcons`] set for this breadcrumb.
    pub fn icons(mut self, icons: WidgetIcons) -> Self {
        self.icons = icons;
        self
    }

    /// Overrides the [`WidgetThemeRuntime`] instead of inheriting from [`crate::provide_widget_theme`].
    pub fn theme(mut self, runtime: WidgetThemeRuntime) -> Self {
        self.theme = Some(runtime);
        self
    }

    /// Customizes the resolved [`BreadcrumbStyle`] container chrome.
    pub fn style_with(mut self, f: impl Fn(&mut BreadcrumbStyle) + 'static) -> Self {
        self.style_hook = Some(Rc::new(move |style, _| {
            f(style);
            Ok(())
        }));
        self
    }

    /// Customizes the resolved [`BreadcrumbStyle`] with reactive [`ReadContext`] access.
    pub fn style_with_cx(
        mut self,
        f: impl Fn(&mut BreadcrumbStyle, &ReadContext<'_>) -> Result<()> + 'static,
    ) -> Self {
        self.style_hook = Some(Rc::new(f));
        self
    }

    /// Customizes each resolved [`BreadcrumbItemStyle`] for its interactive [`BreadcrumbItemState`].
    pub fn item_style_with(
        mut self,
        f: impl Fn(&mut BreadcrumbItemStyle, BreadcrumbItemState) + 'static,
    ) -> Self {
        self.item_style_hook = Some(Rc::new(move |style, state, _| {
            f(style, state);
            Ok(())
        }));
        self
    }

    /// Wraps or replaces the built root [`Div`] before returning it.
    pub fn decorate(
        mut self,
        f: impl FnOnce(Div, &mut Context<'_>) -> Result<AnyElement> + 'static,
    ) -> Self {
        self.decorator = Some(Box::new(f));
        self
    }
}

impl Styled for Breadcrumb {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.user_style
    }
}

impl Render for Breadcrumb {
    fn render(self, cx: &mut Context<'_>) -> impl IntoElement {
        let explicit_theme = self.theme;
        let runtime = resolve_widget_theme(cx, explicit_theme);
        let resolved_icons = Rc::new(resolve_icons(cx, &self.icons));

        let disabled_prop = self.disabled;
        let is_disabled = cx
            .derived({
                let disabled_prop = disabled_prop.clone();
                move |r| Ok(r.read_prop(&disabled_prop)?)
            })
            .expect("breadcrumb disabled signal");

        let resolver = BreadcrumbStyleResolver {
            runtime,
            variant: self.variant,
            size: self.size,
            style_hook: self.style_hook,
            item_style_hook: self.item_style_hook,
        };

        let chrome = cx
            .derived({
                let resolver = resolver.clone();
                move |r| resolver.resolve_chrome(r)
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
                    let push_item = |out: &mut Vec<SegmentKey>, idx: usize| -> Result<()> {
                        let item = &items[idx];
                        let is_current = if explicit_current {
                            item.current
                        } else {
                            idx + 1 == items.len()
                        };
                        let label = r.read_prop(&item.label)?;
                        out.push(SegmentKey::Item {
                            id: item.id.clone(),
                            label,
                            index: idx,
                            is_first: out.is_empty(),
                            is_current,
                            disabled: item.disabled,
                            has_icon: item.icon.is_some(),
                        });
                        Ok(())
                    };

                    for idx in ranges.leading {
                        push_item(&mut keys, idx)?;
                    }
                    if !ranges.collapsed.is_empty() {
                        let start = ranges.collapsed.start;
                        let end = ranges.collapsed.end;
                        let mut collapsed = Vec::with_capacity(end - start);
                        for item in &items[start..end] {
                            collapsed.push((
                                item.id.clone(),
                                r.read_prop(&item.label)?,
                                item.disabled,
                            ));
                        }
                        keys.push(SegmentKey::Ellipsis {
                            is_first: keys.is_empty(),
                            range_start: start,
                            range_end: end,
                            collapsed,
                        });
                    }
                    for idx in ranges.trailing {
                        push_item(&mut keys, idx)?;
                    }
                    Ok(keys)
                }
            })
            .expect("breadcrumb segment keys");

        let reduced_motion = runtime
            .and_then(|rt| cx.read(rt.state_signal()).ok().map(|s| s.reduced_motion))
            .unwrap_or(false);
        let anim_duration = if reduced_motion {
            Duration::ZERO
        } else {
            cx.read(chrome)
                .map(|c| c.transition_duration)
                .unwrap_or(Duration::from_millis(120))
        };
        let timing = Transition::new(anim_duration).ease_out();

        let separator = self.separator;
        let on_navigate = self.on_navigate;

        let list = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap(Property::from_signal(chrome, |c| {
                AbsoluteLength::from(c.gap)
            }))
            .opacity(Property::from_signal(chrome, |c| c.opacity))
            .role(Role::List)
            .keyed_children(segment_keys, {
                let resolver = resolver.clone();
                let items_source = items_source.clone();
                let resolved_icons = Rc::clone(&resolved_icons);
                let separator = separator.clone();
                let on_navigate = on_navigate.clone();
                let disabled_prop = disabled_prop.clone();
                move |seg| {
                    let resolver = resolver.clone();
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
                                AbsoluteLength::from(c.gap)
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
                                            let resolver = resolver.clone();
                                            move |r| {
                                                let disabled =
                                                    *r.read(is_disabled)? || item_disabled;
                                                resolver.resolve_item(
                                                    r,
                                                    BreadcrumbItemState {
                                                        current: true,
                                                        ellipsis: false,
                                                        hovered: false,
                                                        pressed: false,
                                                        focused: false,
                                                        disabled,
                                                    },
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
                                            .h(Property::from_signal(current_vis, |v| {
                                                Length::from(v.height)
                                            }))
                                            .pr(Property::from_signal(current_vis, |v| {
                                                AbsoluteLength::from(v.padding_x)
                                            }))
                                            .pl(Property::from_signal(current_vis, |v| {
                                                AbsoluteLength::from(v.padding_x)
                                            }))
                                            .gap(Property::from_signal(current_vis, |v| {
                                                AbsoluteLength::from(v.gap)
                                            }))
                                            .rounded(Property::from_signal(current_vis, |v| {
                                                AbsoluteLength::from(v.radius)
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
                                            let resolver = resolver.clone();
                                            move |r| {
                                                let disabled = *r.read(item_disabled_sig)?;
                                                resolver.resolve_item(
                                                    r,
                                                    BreadcrumbItemState {
                                                        current: false,
                                                        ellipsis: false,
                                                        hovered: !disabled && *r.read(hovered)?,
                                                        pressed: !disabled && *r.read(pressed)?,
                                                        focused: !disabled
                                                            && *r.read(focus_visible)?,
                                                        disabled,
                                                    },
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
                                            .h(Property::from_signal(item_vis, |v| {
                                                Length::from(v.height)
                                            }))
                                            .pr(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.padding_x)
                                            }))
                                            .pl(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.padding_x)
                                            }))
                                            .gap(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.gap)
                                            }))
                                            .rounded(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.radius)
                                            }))
                                            .bg(Property::from_signal(item_vis, |v| {
                                                Background::Fixed(v.bg.clone())
                                            }))
                                            .opacity(Property::from_signal(item_vis, |v| v.opacity))
                                            .outline_style(Property::from_signal(item_vis, |v| {
                                                v.focus_ring.style
                                            }))
                                            .outline_width(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.focus_ring.width)
                                            }))
                                            .outline_offset(Property::from_signal(item_vis, |v| {
                                                AbsoluteLength::from(v.focus_ring.offset)
                                            }))
                                            .outline_color(Property::from_signal(item_vis, |v| {
                                                v.focus_ring.color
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

                                let resolver_btn = resolver.clone();
                                let disabled_menu = disabled_prop.clone();
                                let mut ellipsis_menu =
                                    DropdownMenu::custom(menu_items, move |trigger| {
                                        component(move |cx| {
                                            let hovered = cx.signal(false);
                                            let pressed = cx.signal(false);
                                            let focus_visible = cx.signal(false);
                                            let open_sig = trigger.open();
                                            let btn_vis = cx
                                                .derived({
                                                    let resolver_btn = resolver_btn.clone();
                                                    move |r| {
                                                        let disabled = *r.read(is_disabled)?;
                                                        let active = *r.read(pressed)?
                                                            || *r.read(open_sig)?;
                                                        resolver_btn.resolve_item(
                                                            r,
                                                            BreadcrumbItemState {
                                                                current: false,
                                                                ellipsis: true,
                                                                hovered: !disabled
                                                                    && *r.read(hovered)?,
                                                                pressed: !disabled && active,
                                                                focused: !disabled
                                                                    && *r.read(focus_visible)?,
                                                                disabled,
                                                            },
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
                                                .h(Property::from_signal(btn_vis, |v| {
                                                    Length::from(v.height)
                                                }))
                                                .min_w(Property::from_signal(btn_vis, |v| {
                                                    v.min_width
                                                        .map(Length::from)
                                                        .unwrap_or(Length::Auto)
                                                }))
                                                .pr(Property::from_signal(btn_vis, |v| {
                                                    AbsoluteLength::from(v.padding_x)
                                                }))
                                                .pl(Property::from_signal(btn_vis, |v| {
                                                    AbsoluteLength::from(v.padding_x)
                                                }))
                                                .rounded(Property::from_signal(btn_vis, |v| {
                                                    AbsoluteLength::from(v.radius)
                                                }))
                                                .bg(Property::from_signal(btn_vis, |v| {
                                                    Background::Fixed(v.bg.clone())
                                                }))
                                                .opacity(Property::from_signal(btn_vis, |v| {
                                                    v.opacity
                                                }))
                                                .outline_style(Property::from_signal(
                                                    btn_vis,
                                                    |v| v.focus_ring.style,
                                                ))
                                                .outline_width(Property::from_signal(
                                                    btn_vis,
                                                    |v| AbsoluteLength::from(v.focus_ring.width),
                                                ))
                                                .outline_offset(Property::from_signal(
                                                    btn_vis,
                                                    |v| AbsoluteLength::from(v.focus_ring.offset),
                                                ))
                                                .outline_color(Property::from_signal(
                                                    btn_vis,
                                                    |v| v.focus_ring.color,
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
                                    .disabled(disabled_menu);

                                if let Some(rt) = explicit_theme {
                                    ellipsis_menu = ellipsis_menu.theme(rt);
                                }

                                wrapper = wrapper.child(ellipsis_menu);
                            }
                        }

                        wrapper
                    })
                }
            });

        let mut root = div()
            .role(Role::Region)
            .label(self.accessible_label)
            .child(list);
        root.style().refine(&self.user_style);

        if let Some(decorator) = self.decorator {
            return decorator(root, cx).unwrap_or_else(|_| div().w(px(0.0)).into_element());
        }
        root.into_element()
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
        assert_eq!(
            collapse_breadcrumb_indices(6, Some(4), 1, None),
            CollapsedBreadcrumbs {
                leading: 0..1,
                collapsed: 1..3,
                trailing: 3..6,
            }
        );
        assert_eq!(
            collapse_breadcrumb_indices(7, Some(5), 2, Some(2)),
            CollapsedBreadcrumbs {
                leading: 0..2,
                collapsed: 2..5,
                trailing: 5..7,
            }
        );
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
